// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 48 Global Search depth tests: negated file masks on real directories,
//! live localized invalid-regex error banners (Dark & Light WCAG AA), and region invalidation.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_core::i18n::LocaleId;
use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
use kpui::prelude::{Color, HeadlessHost, Px, Size, WindowId};

use super::format_regex_error_banner;
use super::w24_tests::ModalTestHost;
use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::SearchPanelState;
use crate::theme::KodeThemeId;
use crate::workbench_app::emit::common::key as make_key;
use crate::workbench_app::i18n::{app_locale, set_app_locale, test_locale_guard};
use crate::workbench_app::input::restart_search;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::{DrawerMode, PanelId, SettingsState};
use crate::workbench_app::theme::{UiTheme, palette_for_preset, theme_colors_for_preset};

static W48_SEARCH_SEQ: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let seq = W48_SEARCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w48-search-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rel_luminance(color: Color) -> f32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    let lin = |ch: u8| {
        let v = f32::from(ch) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast_ratio(fg: Color, bg: Color) -> f32 {
    let l1 = rel_luminance(fg);
    let l2 = rel_luminance(bg);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

fn wait_search_complete(state: &mut WorkbenchState) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let done = {
            let mut c = state.controller.borrow_mut();
            let _ = c.poll_async_services();
            c.search_state() == SearchPanelState::Complete
        };
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut paths: Vec<String> = state
        .controller
        .borrow()
        .all_search_hits()
        .iter()
        .map(|h| h.path.clone())
        .collect();
    paths.sort();
    paths
}

#[test]
fn regex_error_banner_localizes_and_clears_wcag_aa_dark_and_light() {
    let _guard = test_locale_guard();
    let prev = app_locale();

    set_app_locale(LocaleId::EnUs);
    let en = format_regex_error_banner("invalid regex: unclosed '(' group at column 4");
    assert_eq!(en, "Invalid regex: unclosed '(' group at column 4");
    let en_fb = format_regex_error_banner("invalid regular-expression pattern: (?P<bad)");
    assert_eq!(en_fb, "Invalid regex: (?P<bad)");

    set_app_locale(LocaleId::ZhCn);
    let zh = format_regex_error_banner("invalid regex: unclosed character class '[' at column 1");
    assert_eq!(
        zh,
        "正则表达式无效: unclosed character class '[' at column 1"
    );

    set_app_locale(prev);

    for (preset, expected_err) in [
        (
            KodeThemeId::KodeDark,
            Color::from_rgba8_unpremultiplied(0xFA, 0x6E, 0x7B, 0xFF),
        ),
        (
            KodeThemeId::KodeLight,
            Color::from_rgba8_unpremultiplied(0xB4, 0x18, 0x14, 0xFF),
        ),
    ] {
        let colors = theme_colors_for_preset(preset);
        assert_eq!(colors.err, expected_err);
        let ratio = contrast_ratio(colors.err, colors.card);
        assert!(
            ratio >= 4.5,
            "{preset:?} regex error banner contrast {ratio:.2}:1 < 4.5"
        );
    }
}

fn assert_regex_banner_state(
    session: &crate::fixture::WorkbenchSession<ModalTestHost>,
    preset: KodeThemeId,
    hide_zero_summary: bool,
) {
    let search_key = make_key("kode/search");
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or_else(|| panic!("missing left slots"));
    let err_slot = slots
        .iter()
        .find(|s| s.key == search_key.child(59))
        .unwrap_or_else(|| panic!("{preset:?} regex error banner node.child(59) missing"));
    if hide_zero_summary {
        assert!(
            slots.iter().all(|s| s.key != search_key.child(60)),
            "misleading 'No matches' summary must be hidden when regex error is active with 0 hits"
        );
    }
    let err_style = session
        .runtime
        .style_table()
        .get(err_slot.style)
        .unwrap_or_else(|e| panic!("style: {e}"));
    let palette = palette_for_preset(preset);
    let colors = theme_colors_for_preset(preset);
    assert_eq!(
        err_style.paint().foreground().resolve(&palette).unwrap(),
        colors.err
    );
}

#[test]
fn invalid_regex_invalidates_left_and_bottom_emits_error_and_clears_on_fix() {
    let _guard = test_locale_guard();
    let prev = app_locale();
    set_app_locale(LocaleId::EnUs);

    let ws = Scratch::new("regex-ui");
    fs::write(ws.0.join("sample.rs"), "pub fn foo() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("w48-regex", Size::new(Px(1440.0), Px(900.0))))
        .unwrap_or_else(|e| panic!("window: {e}"));
    let host = ModalTestHost {
        window_id: window,
        viewport: Size::new(Px(1440.0), Px(900.0)),
        platform: platform.clone(),
    };
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.0,
        window,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));

    session
        .dispatch_message(WorkbenchMsg::ToggleLeftPanel(PanelId::Search))
        .unwrap_or_else(|e| panic!("open search: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSearchRegex)
        .unwrap_or_else(|e| panic!("enable regex: {e}"));
    let (left_before, bottom_before) = search_versions(&session);

    session
        .dispatch_message(WorkbenchMsg::SearchFocusQuery)
        .unwrap_or_else(|e| panic!("focus search: {e}"));
    platform.push_event(PlatformEvent::TextInput {
        window,
        text: "foo(".to_owned(),
        from_ime: false,
    });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|e| panic!("type invalid regex: {e}"));

    let (left_err, bottom_err) = search_versions(&session);
    assert!(left_err > left_before, "REGION_LEFT search_gen must bump on invalid regex");
    assert!(bottom_err > bottom_before, "REGION_BOTTOM search_gen must bump on invalid regex");
    let has_err = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .shell
        .w6
        .search_view
        .modal
        .regex_error
        .as_deref()
        .is_some_and(|e| e.contains("unclosed '('"));
    assert!(has_err, "invalid regex error must be mirrored to modal state");

    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild dark: {e}"));
    assert_regex_banner_state(&session, KodeThemeId::KodeDark, true);

    session
        .dispatch_message(WorkbenchMsg::SetTheme(UiTheme::Light))
        .unwrap_or_else(|e| panic!("set light: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild light: {e}"));
    assert_regex_banner_state(&session, KodeThemeId::KodeLight, true);

    session
        .dispatch_message(WorkbenchMsg::ToggleSearchRegex)
        .unwrap_or_else(|e| panic!("disable regex: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild fixed: {e}"));
    let after_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or_else(|| panic!("missing left slots after fix"));
    assert!(after_slots.iter().all(|s| s.key != make_key("kode/search").child(59)));

    set_app_locale(prev);
}

fn search_versions(session: &crate::fixture::WorkbenchSession<ModalTestHost>) -> (u64, u64) {
    let shell = &session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .shell;
    let c = session.controller.borrow();
    (
        c.left_panel_version(shell, true).search_gen,
        c.bottom_panel_version(shell, DrawerMode::Split).search_gen,
    )
}

#[test]
fn file_mask_negation_filters_real_temp_directory_matches() {
    let ws = Scratch::new("mask-dir");
    fs::create_dir_all(ws.0.join("src")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(ws.0.join("generated")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("src/app.rs"), "needle_tok\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("src/app_test.rs"), "needle_tok\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("src/config.toml"), "needle_tok\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("generated/gen.rs"), "needle_tok\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("README.md"), "needle_tok\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("Cargo.lock"), "needle_tok\n").unwrap_or_else(|e| panic!("{e}"));

    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    state.shell.search_query = "needle_tok".to_owned();

    // Multi-pattern include.
    state.shell.w6.search_view.filters.include_spec = "*.rs, *.toml".to_owned();
    restart_search(&mut state);
    assert_eq!(
        wait_search_complete(&mut state),
        vec!["generated/gen.rs", "src/app.rs", "src/app_test.rs", "src/config.toml"]
    );

    // Include + inline `!exclude` + path-glob exclusion.
    state.shell.w6.search_view.filters.include_spec = "*.rs, !*_test.rs, !generated/**".to_owned();
    restart_search(&mut state);
    assert_eq!(wait_search_complete(&mut state), vec!["src/app.rs"]);

    // Exclude-only mask (`!*.lock, !*.md`).
    state.shell.w6.search_view.filters.include_spec = "!*.lock, !*.md".to_owned();
    restart_search(&mut state);
    assert_eq!(
        wait_search_complete(&mut state),
        vec!["generated/gen.rs", "src/app.rs", "src/app_test.rs", "src/config.toml"]
    );
}
