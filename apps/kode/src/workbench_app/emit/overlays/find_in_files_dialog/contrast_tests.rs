// @author kongweiguang
#![deny(unsafe_code)]

//! WCAG AA contrast and settled-header regression tests for Find/Replace in Files rows.

use kode_core::search::SearchHit;
use kpui::prelude::{Color, Px, Size, TextHighlightKind, WindowId};
use std::sync::Arc;

use super::{FindInFilesDialogState, format_header_match_summary, is_results_updating};
use crate::search_panel::SearchPanelState;
use crate::search_panel::view_state::SearchPanelViewState;
use crate::theme::KodeThemeId;
use crate::workbench_app::theme::theme_colors_for_preset;

/// Computes WCAG 2.1 relative luminance for an sRGB color.
fn relative_luminance(color: Color) -> f32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    let linearize = |ch: u8| {
        let v = f32::from(ch) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b)
}

/// Computes WCAG 2.1 contrast ratio (`1.0..=21.0`).
fn contrast_ratio(fg: Color, bg: Color) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

/// Verifies selected rows, unselected snippets, and right-aligned metadata clear WCAG AA
/// (`>= 4.5:1`) across all 12 built-in Dark and Light themes.
#[test]
fn find_in_files_row_palette_clears_wcag_aa_across_all_12_themes() {
    for preset in KodeThemeId::ALL {
        let colors = theme_colors_for_preset(preset);
        let selected_ratio = contrast_ratio(Color::WHITE, colors.accent_fill);
        assert!(
            selected_ratio >= 4.5,
            "{preset:?} selected row white on accent_fill contrast {selected_ratio:.2}:1 < 4.5"
        );
        let snippet_ratio = contrast_ratio(colors.text_body, colors.card);
        assert!(
            snippet_ratio >= 4.5,
            "{preset:?} unselected snippet text_body on card contrast {snippet_ratio:.2}:1 < 4.5"
        );
        let loc_ratio = contrast_ratio(colors.text_muted, colors.card);
        assert!(
            loc_ratio >= 4.5,
            "{preset:?} unselected path/line text_muted on card contrast {loc_ratio:.2}:1 < 4.5"
        );
    }
}

/// Verifies `(updating...)` clears cleanly once search completes even if `refreshing` stayed set.
#[test]
fn find_in_files_header_clears_updating_badge_when_search_completes() {
    let _guard = crate::workbench_app::i18n::test_locale_guard();
    let prev = crate::workbench_app::i18n::app_locale();
    crate::workbench_app::i18n::set_app_locale(kode_core::i18n::LocaleId::EnUs);

    let hits = [SearchHit {
        path: "src/lib.rs".to_owned(),
        line: 1,
        column: 1,
        matched_text: "alpha_old".to_owned(),
        snippet: Arc::from("pub fn alpha_old() -> i32 { 1 }"),
        snippet_match_bytes: 7..16,
    }];
    let mut view_state = SearchPanelViewState::default();
    view_state.begin_refresh();
    let state = FindInFilesDialogState {
        open: true,
        replace_mode: true,
        query: "alpha_old",
        selected_index: 0,
        hits: &hits,
        view_state: &view_state,
        requested_size: (800.0, 560.0),
        regex_error: None,
        results_stale: false,
        replace_enabled: true,
        preview_context: None,
    };

    assert!(is_results_updating(SearchPanelState::Searching, &state));
    assert!(format_header_match_summary(&state, SearchPanelState::Searching).contains("(updating...)"));
    assert!(!is_results_updating(SearchPanelState::Complete, &state));
    assert_eq!(
        format_header_match_summary(&state, SearchPanelState::Complete),
        "1 match in 1 file"
    );
    assert!(!is_results_updating(SearchPanelState::Closed, &state));

    let stale_state = FindInFilesDialogState {
        results_stale: true,
        ..state
    };
    assert!(is_results_updating(SearchPanelState::Complete, &stale_state));
    assert!(format_header_match_summary(&stale_state, SearchPanelState::Complete).contains("(updating...)"));

    crate::workbench_app::i18n::set_app_locale(prev);
}

#[derive(Debug)]
struct LightModalTestHost {
    window_id: WindowId,
    viewport: Size<Px>,
    platform: kpui::platform::MockPlatformHost,
}

impl kpui::host::RuntimeHost for LightModalTestHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(self.window_id)
    }
    fn viewport(&self) -> Size<Px> {
        self.viewport
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn platform_host(&mut self) -> Option<&mut dyn kpui::platform::PlatformHost> {
        Some(&mut self.platform)
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for LightModalTestHost {}

/// Polls async services until the background search finishes with at least `min_hits`.
fn poll_search_settled(
    session: &mut crate::fixture::WorkbenchSession<LightModalTestHost>,
    min_hits: usize,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        let done = {
            let mut c = session.controller.borrow_mut();
            let _ = c.poll_async_services();
            c.search_state() == SearchPanelState::Complete && c.search_hit_count() >= min_hits
        };
        if done {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Asserts full opacity, solid `accent_fill` selection bar, white underline highlight, and muted location text.
fn assert_settled_light_row_styles(
    session: &crate::fixture::WorkbenchSession<LightModalTestHost>,
) {
    let root_key = crate::workbench_app::emit::common::key("kode/overlay/find_in_files");
    let overlay = session.scopes.overlay;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let results_slot = slots
        .iter()
        .find(|s| s.key == root_key.child(10))
        .unwrap_or_else(|| panic!("missing results container"));
    let results_style = session
        .runtime
        .style_table()
        .get(results_slot.style)
        .unwrap_or_else(|e| panic!("missing results style: {e}"));
    assert!(
        (results_style.paint().opacity() - 1.0).abs() < 0.001,
        "settled search results must render at full 1.0 opacity, got {}",
        results_style.paint().opacity()
    );
    let light = theme_colors_for_preset(KodeThemeId::KodeLight);
    let palette = crate::workbench_app::theme::palette_for_preset(KodeThemeId::KodeLight);
    let bar_slot = slots
        .iter()
        .find(|s| s.key == root_key.child(100).child(9))
        .unwrap_or_else(|| panic!("missing selected row bar"));
    let bar_style = session
        .runtime
        .style_table()
        .get(bar_slot.style)
        .unwrap_or_else(|e| panic!("missing bar style: {e}"));
    assert_eq!(
        bar_style.paint().background().resolve(&palette).unwrap(),
        light.accent_fill
    );
    let (row0_snippet_idx, _) = slots
        .iter()
        .enumerate()
        .find(|(_, s)| s.key == root_key.child(100).child(2))
        .unwrap_or_else(|| panic!("missing selected snippet slot"));
    let row0_hl = session
        .runtime
        .kernel()
        .committed_text_highlights(overlay, row0_snippet_idx as u32)
        .unwrap_or_default();
    assert_eq!(row0_hl.len(), 1);
    assert_eq!(row0_hl[0].kind(), TextHighlightKind::Underline);
    let hl_style = session
        .runtime
        .style_table()
        .get(row0_hl[0].style())
        .unwrap_or_else(|e| panic!("missing highlight style: {e}"));
    assert_eq!(
        hl_style.paint().foreground().resolve(&palette).unwrap(),
        Color::WHITE
    );
    let row1_loc = slots
        .iter()
        .find(|s| s.key == root_key.child(101).child(1))
        .unwrap_or_else(|| panic!("missing unselected loc slot"));
    let row1_loc_style = session
        .runtime
        .style_table()
        .get(row1_loc.style)
        .unwrap_or_else(|e| panic!("missing loc style: {e}"));
    assert_eq!(
        row1_loc_style.paint().foreground().resolve(&palette).unwrap(),
        light.text_muted
    );
}

/// Verifies committed settled rows use full opacity, solid `accent_fill` selection bar, white
/// underline match highlight on row 0, and `text.body` / `text.muted` on unselected row 1.
#[test]
fn find_in_files_settled_light_rows_emit_crisp_opacity_and_highlights() {
    use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};

    let dir = std::env::temp_dir().join(format!("kode-w33-find-contrast-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        dir.join("regex_target.rs"),
        "pub fn alpha_old() -> i32 { 1 }\npub fn beta_old() -> i32 { 2 }\n",
    );
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("find-contrast", Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("window create failed: {e}"));
    let host = LightModalTestHost {
        window_id: window,
        viewport: Size::new(Px(1280.0), Px(820.0)),
        platform: platform.clone(),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        window,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::SetTheme(
            crate::workbench_app::theme::UiTheme::Light,
        ))
        .unwrap_or_else(|e| panic!("set light theme failed: {e}"));

    platform.push_event(PlatformEvent::KeyInput {
        window,
        virtual_key: 0x52,
        pressed: true,
        modifiers: 0x0003,
    });
    platform.push_event(PlatformEvent::TextInput {
        window,
        text: "_old".to_owned(),
        from_ime: false,
    });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("run failed: {e}"));
    poll_search_settled(&mut session, 2);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    assert_settled_light_row_styles(&session);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Verifies empty results and preview panes suppress misleading "No matches found" /
/// "No match selected" hints while a regex syntax error banner is active.
#[test]
fn find_in_files_suppresses_empty_hints_while_regex_error_is_active() {
    use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
    use kpui::prelude::NodeKey;

    let dir = std::env::temp_dir().join(format!("kode-w49-regex-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("a.rs"), "pub fn demo() {}\n");
    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("find-regex-err", Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("window create failed: {e}"));
    let host = LightModalTestHost {
        window_id: window,
        viewport: Size::new(Px(1280.0), Px(820.0)),
        platform: platform.clone(),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        window,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::ToggleSearchRegex)
        .unwrap_or_else(|e| panic!("toggle regex failed: {e}"));

    platform.push_event(PlatformEvent::KeyInput {
        window,
        virtual_key: 0x46,
        pressed: true,
        modifiers: 0x0003,
    });
    platform.push_event(PlatformEvent::TextInput {
        window,
        text: "(unclosed".to_owned(),
        from_ime: false,
    });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("run failed: {e}"));
    let _ = session.controller.borrow_mut().poll_async_services();
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));

    let root_key = crate::workbench_app::emit::common::key("kode/overlay/find_in_files");
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let has_node = |k: NodeKey| slots.iter().any(|s| s.key == k);
    assert!(has_node(root_key.child(60)), "expected regex error banner slot");
    assert!(
        !has_node(root_key.child(100)),
        "must suppress 'No matches found' row while regex_error is active"
    );
    assert!(
        !has_node(root_key.child(21)),
        "must suppress 'No match selected' row while regex_error is active"
    );
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

fn assert_regex_error_cleared_modal(
    session: &crate::fixture::WorkbenchSession<LightModalTestHost>,
) {
    use kpui::prelude::NodeKey;
    let (search_state, hit_count, rx_err, stale, repl_ok) = {
        let c = session.controller.borrow();
        let (e, s, r) = c.search_validation_state();
        (c.search_state(), c.all_search_hits().len(), e.map(str::to_owned), s, r)
    };
    assert_ne!(search_state, SearchPanelState::Searching, "invalid regex must stop searching");
    assert_eq!(hit_count, 0, "stale hits must be cleared on invalid regex");
    assert!(rx_err.is_some(), "regex_error must be populated");
    assert!(!stale, "results_stale must be false after clearing stale hits");
    assert!(!repl_ok, "replace must remain disabled on invalid regex");

    let root_key = crate::workbench_app::emit::common::key("kode/overlay/find_in_files");
    let overlay = session.scopes.overlay;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(overlay)
        .unwrap_or_else(|| panic!("missing overlay slots"));
    let has_node = |k: NodeKey| slots.iter().any(|s| s.key == k);
    assert!(has_node(root_key.child(60)), "expected regex error banner");
    assert!(!has_node(root_key.child(100)), "stale result row must not render");
    assert!(!has_node(root_key.child(21)), "stale preview header must not render");
    assert!(!has_node(root_key.child(200)), "stale preview lines must not render");
    let summary_text = slots
        .iter()
        .find(|s| s.key == root_key.child(16))
        .and_then(|slot| session.runtime.kernel().committed_text(overlay, slot))
        .unwrap_or_default();
    assert!(
        !summary_text.contains("updating") && !summary_text.contains("1 match"),
        "header summary must be blank on regex error, got: {summary_text:?}"
    );
}

/// Regression test: transitioning from a valid regex search (`"foo"`, 1 match) to an invalid
/// regex (`"foo("`) immediately cancels searching, clears stale hits/preview, and hides the
/// match summary and `(updating...)` badge while keeping the inline regex error banner visible.
#[test]
fn find_in_files_clears_stale_hits_updating_badge_and_preview_on_regex_error() {
    use kpui::platform::{MockPlatformHost, PlatformEvent, PlatformHost, WindowConfig};
    let _guard = crate::workbench_app::i18n::test_locale_guard();
    let prev = crate::workbench_app::i18n::app_locale();
    crate::workbench_app::i18n::set_app_locale(kode_core::i18n::LocaleId::EnUs);
    let dir = std::env::temp_dir().join(format!("kode-w50-regex-stale-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("sample.rs"), "pub fn foo() {}\n");

    let mut platform = MockPlatformHost::new();
    let window = platform
        .create_window(WindowConfig::new("find-stale-regex", Size::new(Px(1280.0), Px(820.0))))
        .unwrap_or_else(|e| panic!("window create failed: {e}"));
    let host = LightModalTestHost {
        window_id: window,
        viewport: Size::new(Px(1280.0), Px(820.0)),
        platform: platform.clone(),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &dir,
        window,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::ToggleSearchRegex)
        .unwrap_or_else(|e| panic!("toggle regex failed: {e}"));

    // Seed a completed valid regex search (`"foo"` -> 1 match) before typing `"foo("` in the modal.
    let valid_query = kode_core::search::SearchQuery::new("foo").with_regex(true);
    let started = session
        .controller
        .borrow_mut()
        .start_live_search(valid_query)
        .unwrap_or_else(|e| panic!("valid search failed: {e}"));
    assert!(started);
    poll_search_settled(&mut session, 1);
    assert_eq!(session.controller.borrow().all_search_hits().len(), 1);

    platform.push_event(PlatformEvent::KeyInput {
        window, virtual_key: 0x46, pressed: true, modifiers: 0x0003,
    });
    platform.push_event(PlatformEvent::TextInput { window, text: "foo(".to_owned(), from_ime: false });
    platform.push_event(PlatformEvent::CloseRequested { window });
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("run invalid failed: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild failed: {e}"));
    assert_regex_error_cleared_modal(&session);

    crate::workbench_app::i18n::set_app_locale(prev);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
