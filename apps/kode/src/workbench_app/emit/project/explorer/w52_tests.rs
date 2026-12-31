// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 52 tests for Explorer sort option checkmarks, inline filter bar polish, and WCAG AA contrast.

use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, WindowId};

use super::*;
use crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode;
use crate::workbench_app::messages::explorer_drag::{
    encode_filter_clear, encode_filter_toggle, encode_set_sort_mode, encode_toggle_folders_first,
};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::PopupKind;

fn srgb_luminance(color: kpui::types::Color) -> f32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    let lin = |ch: u8| {
        let v = f32::from(ch) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast_ratio(fg: kpui::types::Color, bg: kpui::types::Color) -> f32 {
    let (l1, l2) = (srgb_luminance(fg), srgb_luminance(bg));
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

fn scratch_dir(tag: &str) -> std::path::PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-w52-{tag}-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("zeta_dir"));
    let _ = std::fs::write(dir.join("alpha.toml"), "a = 1\n");
    let _ = std::fs::write(dir.join("beta.rs"), "fn b() {}\n");
    let _ = std::fs::write(dir.join("gamma.md"), "# g\n");
    dir
}

fn settle(session: &crate::fixture::WorkbenchSession<HeadlessHost>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline && session.controller.borrow().explorer_has_pending() {
        session.controller.borrow_mut().poll_explorer();
        std::thread::yield_now();
    }
}

fn menu_item_icon(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    label: &str,
) -> Option<kpui::render::IconSource> {
    let kernel = session.runtime.kernel();
    let overlay = session.scopes.overlay;
    let slots = kernel.committed_scope_slots(overlay).unwrap_or(&[]);
    let (idx, row_slot) = slots.iter().enumerate().find(|(i, _)| {
        matches!(
            kernel.committed_a11y(overlay, *i as u32),
            Some((SemanticRole::MenuItem, name)) if name == label
        )
    })?;
    let _ = idx;
    let icon_key = row_slot.key.child(1);
    slots
        .iter()
        .find(|s| s.key == icon_key)
        .and_then(|s| kernel.committed_icon_source(overlay, s))
}

#[test]
fn explorer_options_popup_moves_checkmarks_for_sort_mode_and_folders_first() {
    let dir = scratch_dir("popup-checks");
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    settle(&session);

    let sort_name = crate::workbench_app::i18n::tr("explorer-menu-sort-name");
    let sort_type = crate::workbench_app::i18n::tr("explorer-menu-sort-type");
    let folders_first = crate::workbench_app::i18n::tr("explorer-menu-folders-first");
    let check = KodeIcon::Check.source();

    // Default: Sort by Name + Folders Always on Top checked.
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::ExplorerMore))
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.rebuild_frame();
    assert_eq!(menu_item_icon(&session, &sort_name), Some(check));
    assert_ne!(menu_item_icon(&session, &sort_type), Some(check));
    assert_eq!(menu_item_icon(&session, &folders_first), Some(check));

    // Switch to Sort by Type and toggle Folders Always on Top off.
    session
        .dispatch_message(WorkbenchMsg::ExplorerDrag(encode_set_sort_mode(ExplorerSortMode::Type)))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ExplorerDrag(encode_toggle_folders_first()))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::ExplorerMore))
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.rebuild_frame();
    assert_ne!(menu_item_icon(&session, &sort_name), Some(check));
    assert_eq!(menu_item_icon(&session, &sort_type), Some(check));
    assert_ne!(menu_item_icon(&session, &folders_first), Some(check));

    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Debug)]
struct FilterHost(Size<Px>, std::collections::VecDeque<kpui::prelude::PlatformEvent>);

impl kpui::host::RuntimeHost for FilterHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(WindowId::INVALID)
    }
    fn viewport(&self) -> Size<Px> {
        self.0
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn next_event(&mut self) -> Result<Option<kpui::prelude::PlatformEvent>, kpui::host::HostError> {
        Ok(self.1.pop_front())
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for FilterHost {}

fn settle_host<H: crate::fixture::host::HitTestHostExt>(
    session: &crate::fixture::WorkbenchSession<H>,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline && session.controller.borrow().explorer_has_pending() {
        session.controller.borrow_mut().poll_explorer();
        std::thread::yield_now();
    }
}

fn run_filter_case(dir: &std::path::Path, query: &str) -> (bool, Option<String>, bool, String, bool) {
    use kpui::prelude::PlatformEvent;
    let events = std::collections::VecDeque::from([
        PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: query.to_owned(),
            from_ime: false,
        },
        PlatformEvent::WindowDestroyed {
            window: WindowId::INVALID,
        },
    ]);
    let viewport = Size::new(Px(1280.0), Px(820.0));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        FilterHost(viewport, events),
        dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    settle_host(&session);
    session
        .dispatch_message(WorkbenchMsg::ExplorerDrag(encode_filter_toggle()))
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.run_until_close();
    let _ = session.runtime.rebuild_frame();

    let bar_key = key("kode/project/tree").child(20);
    let clear_key = bar_key.child(4);
    let badge_key = bar_key.child(3);
    let expected_clear = crate::workbench_app::i18n::tr("explorer-filter-clear");
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or(&[]);
    let has_clear = slots.iter().enumerate().any(|(idx, s)| {
        s.key == clear_key
            && session.runtime.kernel().committed_a11y(session.scopes.left, idx as u32)
                == Some((SemanticRole::Button, expected_clear.as_str()))
    });
    let badge_text = slots
        .iter()
        .find(|s| s.key == badge_key)
        .and_then(|s| session.runtime.kernel().committed_text(session.scopes.left, s))
        .map(str::to_owned);

    session
        .dispatch_message(WorkbenchMsg::ExplorerDrag(encode_filter_clear()))
        .unwrap_or_else(|e| panic!("{e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let res = (
        has_clear,
        badge_text,
        st.0.shell.w6.explorer_filter_open,
        st.0.shell.w6.explorer_filter_query.clone(),
        st.0.shell.w6.explorer_filter_focused,
    );
    drop(session);
    res
}

#[test]
fn inline_filter_bar_shows_clear_and_match_badge_only_when_query_is_non_empty() {
    let dir = scratch_dir("filter-ui");
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    settle(&session);

    let bar_key = key("kode/project/tree").child(20);
    let clear_key = bar_key.child(4);
    let badge_key = bar_key.child(3);
    let expected_empty = crate::workbench_app::i18n::tr("explorer-filter-no-matches");

    // Empty query: clear button and match badge remain hidden.
    session
        .dispatch_message(WorkbenchMsg::ExplorerDrag(encode_filter_toggle()))
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.rebuild_frame();
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == bar_key));
    assert!(!slots.iter().any(|s| s.key == clear_key));
    assert!(!slots.iter().any(|s| s.key == badge_key));
    drop(session);

    // Matching query via live TextInput: clear button (`Clear Explorer Filter`) + count badge.
    let (has_clear, badge_text, open_after, query_after, focused_after) =
        run_filter_case(&dir, "alpha");
    assert!(has_clear, "expected clear button for non-empty filter");
    assert!(
        badge_text.as_deref().and_then(|t| t.parse::<usize>().ok()).is_some_and(|n| n > 0),
        "expected numeric match count, got {badge_text:?}"
    );
    assert!(open_after);
    assert!(query_after.is_empty());
    assert!(focused_after);

    // Zero-match query via live TextInput: badge displays localized "No matches".
    let (has_clear_zero, zero_badge, _, _, _) = run_filter_case(&dir, "zzz_missing_file");
    assert!(has_clear_zero);
    assert_eq!(zero_badge.as_deref(), Some(expected_empty.as_str()));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn filter_match_count_excludes_kept_ancestor_directories() {
    use kode_core::workspace::GitFileStatus;
    use kpui::types::RowKey;

    let make_row = |id: u64, path: &str, label: &str, depth: u16, is_dir: bool| {
        crate::explorer::ExplorerRow {
            key: RowKey::new(id).unwrap_or_else(|| panic!("nonzero row key")),
            path: path.to_owned(),
            label: label.to_owned(),
            depth,
            expanded: is_dir,
            has_children: is_dir,
            status: GitFileStatus::Clean,
            badge: None,
            selected: false,
            dirty_descendant: false,
        }
    };
    let rows = vec![
        make_row(1, "", "ws_explorer", 0, true),
        make_row(2, "zeta_dir", "zeta_dir", 1, true),
        make_row(3, "zeta_dir/beta.rs", "beta.rs", 2, false),
    ];
    assert_eq!(count_filter_matches(&rows, "beta"), 1);
    assert_eq!(count_filter_matches(&rows, "BETA"), 1);
    assert_eq!(count_filter_matches(&rows, "zeta_dir/beta"), 1);
    assert_eq!(count_filter_matches(&rows, "zeta beta"), 1);
    assert_eq!(count_filter_matches(&rows, "zeta_dir"), 1);
    assert_eq!(count_filter_matches(&rows, "missing"), 0);

    // Also verify the live rendered badge inside the Explorer filter bar reports "1" (not "3").
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("ws_explorer-w53-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("zeta_dir"));
    let _ = std::fs::write(dir.join("zeta_dir").join("beta.rs"), "fn b() {}\n");
    let (_, badge_text, _, _, _) = run_filter_case(&dir, "beta");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(badge_text.as_deref(), Some("1"));
}

#[test]
fn inline_filter_bar_clears_wcag_aa_contrast_in_dark_and_light() {
    use crate::workbench_app::theme::UiTheme;
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let c = theme.colors();
        assert!(
            contrast_ratio(c.text_body, c.input_bg) >= 4.5,
            "{theme:?} filter query contrast {:.2} < 4.5",
            contrast_ratio(c.text_body, c.input_bg)
        );
        assert!(
            contrast_ratio(c.text_muted, c.input_bg) >= 4.5,
            "{theme:?} filter badge/clear contrast {:.2} < 4.5",
            contrast_ratio(c.text_muted, c.input_bg)
        );
    }
}
