// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer tests for sort option checkmarks, inline filter bar polish, match counts,
//! and Dark/Light WCAG AA contrast.

use std::collections::VecDeque;
use std::path::Path;

use kpui::kit::contrast_ratio;
use kpui::prelude::{HeadlessHost, PlatformEvent, Px, SemanticRole, Size, WindowId};

use super::*;
use crate::test_support::{EventQueueHost, TempWorkspace, text_input};
use crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::explorer_drag::{
    encode_filter_clear, encode_filter_toggle, encode_set_sort_mode, encode_toggle_folders_first,
};
use crate::workbench_app::shell_state::PopupKind;

fn make_filter_ws(tag: &str) -> TempWorkspace {
    let ws = TempWorkspace::new(tag);
    ws.mkdir("zeta_dir");
    ws.write("alpha.toml", "a = 1\n");
    ws.write("beta.rs", "fn b() {}\n");
    ws.write("gamma.md", "# g\n");
    ws
}

fn settle<H: crate::fixture::host::HitTestHostExt>(session: &crate::fixture::WorkbenchSession<H>) {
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
    let (_, row_slot) = slots.iter().enumerate().find(|(i, _)| {
        matches!(kernel.committed_a11y(overlay, *i as u32), Some((SemanticRole::MenuItem, name)) if name == label)
    })?;
    let icon_key = row_slot.key.child(1);
    slots.iter().find(|s| s.key == icon_key).and_then(|s| kernel.committed_icon_source(overlay, s))
}

fn run_filter_case(dir: &Path, query: &str) -> (bool, Option<String>, bool, String, bool) {
    let events = VecDeque::from([
        text_input(query),
        PlatformEvent::WindowDestroyed { window: WindowId::INVALID },
    ]);
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        EventQueueHost::new(Size::new(Px(1280.0), Px(820.0)), events),
        dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    settle(&session);
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_filter_toggle())).unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.run_until_close();
    let _ = session.runtime.rebuild_frame();

    let bar_key = key("kode/project/tree").child(20);
    let expected_clear = crate::workbench_app::i18n::tr("explorer-filter-clear");
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    let has_clear = slots.iter().enumerate().any(|(idx, s)| {
        s.key == bar_key.child(4)
            && session.runtime.kernel().committed_a11y(session.scopes.left, idx as u32)
                == Some((SemanticRole::Button, expected_clear.as_str()))
    });
    let badge_text = slots
        .iter()
        .find(|s| s.key == bar_key.child(3))
        .and_then(|s| session.runtime.kernel().committed_text(session.scopes.left, s))
        .map(str::to_owned);
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_filter_clear())).unwrap_or_else(|e| panic!("{e}"));
    let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    (
        has_clear,
        badge_text,
        st.0.shell.w6.explorer_filter_open,
        st.0.shell.w6.explorer_filter_query.clone(),
        st.0.shell.w6.explorer_filter_focused,
    )
}

#[test]
fn explorer_options_popup_moves_checkmarks_for_sort_mode_and_folders_first() {
    let ws = make_filter_ws("popup-checks");
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        ws.path(),
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    settle(&session);
    let sort_name = crate::workbench_app::i18n::tr("explorer-menu-sort-name");
    let sort_type = crate::workbench_app::i18n::tr("explorer-menu-sort-type");
    let folders_first = crate::workbench_app::i18n::tr("explorer-menu-folders-first");
    let check = KodeIcon::Check.source();

    session.dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::ExplorerMore)).unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.rebuild_frame();
    assert_eq!(menu_item_icon(&session, &sort_name), Some(check));
    assert_ne!(menu_item_icon(&session, &sort_type), Some(check));
    assert_eq!(menu_item_icon(&session, &folders_first), Some(check));

    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_set_sort_mode(ExplorerSortMode::Type))).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_toggle_folders_first())).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::TogglePopup(PopupKind::ExplorerMore)).unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.rebuild_frame();
    assert_ne!(menu_item_icon(&session, &sort_name), Some(check));
    assert_eq!(menu_item_icon(&session, &sort_type), Some(check));
    assert_ne!(menu_item_icon(&session, &folders_first), Some(check));
}

#[test]
fn inline_filter_bar_shows_clear_and_match_badge_only_when_query_is_non_empty() {
    let ws = make_filter_ws("filter-ui");
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        ws.path(),
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    settle(&session);
    let bar_key = key("kode/project/tree").child(20);
    session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_filter_toggle())).unwrap_or_else(|e| panic!("{e}"));
    let _ = session.runtime.rebuild_frame();
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.left).unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == bar_key));
    assert!(!slots.iter().any(|s| s.key == bar_key.child(4) || s.key == bar_key.child(3)));
    drop(session);

    let (has_clear, badge_text, open_after, query_after, focused_after) = run_filter_case(ws.path(), "alpha");
    assert!(has_clear && badge_text.as_deref().and_then(|t| t.parse::<usize>().ok()).is_some_and(|n| n > 0));
    assert!(open_after && query_after.is_empty() && focused_after);

    let expected_empty = crate::workbench_app::i18n::tr("explorer-filter-no-matches");
    let (has_clear_zero, zero_badge, _, _, _) = run_filter_case(ws.path(), "zzz_missing_file");
    assert!(has_clear_zero && zero_badge.as_deref() == Some(expected_empty.as_str()));
}

#[test]
fn filter_match_count_excludes_kept_ancestor_directories() {
    use kode_core::workspace::GitFileStatus;
    use kpui::types::RowKey;

    let make_row = |id: u64, path: &str, label: &str, depth: u16, is_dir: bool| crate::explorer::ExplorerRow {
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
    };
    let rows = vec![
        make_row(1, "", "ws_explorer", 0, true),
        make_row(2, "zeta_dir", "zeta_dir", 1, true),
        make_row(3, "zeta_dir/beta.rs", "beta.rs", 2, false),
    ];
    for (q, expected) in [("beta", 1), ("BETA", 1), ("zeta_dir/beta", 1), ("zeta beta", 1), ("zeta_dir", 1), ("missing", 0)] {
        assert_eq!(count_filter_matches(&rows, q), expected, "query {q}");
    }

    let ws = TempWorkspace::new("filter-count-live");
    ws.write("zeta_dir/beta.rs", "fn b() {}\n");
    let (_, badge_text, _, _, _) = run_filter_case(ws.path(), "beta");
    assert_eq!(badge_text.as_deref(), Some("1"));
}

#[test]
fn inline_filter_bar_clears_wcag_aa_contrast_in_dark_and_light() {
    use crate::workbench_app::theme::UiTheme;
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let c = theme.colors();
        assert!(contrast_ratio(c.text_body, c.input_bg) >= 4.5);
        assert!(contrast_ratio(c.text_muted, c.input_bg) >= 4.5);
    }
}
