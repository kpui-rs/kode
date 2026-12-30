// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for the `Ctrl+E` two-column Recent Files popup state, routing, and emission.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::platform::PlatformEvent;
use kpui::prelude::{NodeKey, Px, SemanticRole, Size, WindowId};

use super::*;
use crate::fixture::create_workbench_runtime;
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::overlays::recent_files::{
    RECENT_FILES_CARD_KEY, RECENT_FILES_HEIGHT_PX, RECENT_FILES_WIDTH_PX, TOOL_WINDOWS,
    dialog_geometry,
};
use crate::workbench_app::input::{MOD_CONTROL, VK_ESCAPE, handle_platform_event};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::PanelId;

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

fn temp_workspace(tag: &str) -> std::path::PathBuf {
    let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-w38-recent-files-{tag}-{}-{id}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
    for (name, body) in [
        ("src/alpha.rs", "pub fn alpha() {}\n"),
        ("src/beta.rs", "pub fn beta() {}\n"),
        ("src/gamma.rs", "pub fn gamma() {}\n"),
        ("README.md", "# Demo\n"),
    ] {
        std::fs::write(dir.join(name), body).unwrap_or_else(|e| panic!("write {name}: {e}"));
    }
    dir
}

fn new_state(dir: &std::path::Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(dir).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.viewport_width = 1280.0;
    state.shell.viewport_height = 820.0;
    state.shell.active_input = ActiveInput::Editor;
    state
}

fn key_down(vk: u32, mods: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers: mods,
    }
}

fn text_input(s: &str) -> PlatformEvent {
    PlatformEvent::TextInput {
        window: WindowId::INVALID,
        text: s.to_owned(),
        from_ime: false,
    }
}

#[test]
fn ctrl_e_opens_two_column_popup_and_preselects_previous_file_for_ping_pong() {
    let dir = temp_workspace("ping-pong");
    let mut state = new_state(&dir);
    {
        let mut c = state.controller.borrow_mut();
        c.open_file("src/alpha.rs").unwrap_or_else(|e| panic!("{e}"));
        c.open_file("src/beta.rs").unwrap_or_else(|e| panic!("{e}"));
        c.open_file("src/gamma.rs").unwrap_or_else(|e| panic!("{e}"));
    }
    state.shell.w6.quick_open.mru.record_file("src/alpha.rs");
    state.shell.w6.quick_open.mru.record_file("src/beta.rs");
    state.shell.w6.quick_open.mru.record_file("src/gamma.rs");

    assert!(handle_platform_event(&mut state, &key_down(VK_E, MOD_CONTROL)));
    assert!(state.shell.w6.recent_files.open);
    assert!(!state.shell.w6.quick_open.open, "Ctrl+E must open dedicated Recent Files popup");
    assert_eq!(state.shell.w6.recent_files.active_column, RecentFilesColumn::Files);
    assert_eq!(state.shell.w6.recent_files.entries[0].path, "src/gamma.rs");
    assert_eq!(state.shell.w6.recent_files.entries[1].path, "src/beta.rs");
    assert_eq!(state.shell.w6.recent_files.selected_file, 1);

    // Trailing 'e' WM_CHAR from Ctrl+E must be suppressed instead of filtering the list.
    assert!(handle_platform_event(&mut state, &text_input("e")));
    assert!(state.shell.w6.recent_files.query.is_empty());

    // Enter jumps straight to the previous file (beta.rs) and closes the popup.
    assert!(handle_platform_event(&mut state, &key_down(VK_RETURN, 0)));
    assert!(!state.shell.w6.recent_files.open);
    assert_eq!(
        state.controller.borrow().active_display_path().as_deref(),
        Some("src/beta.rs")
    );
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn left_right_switches_columns_and_enter_focuses_selected_tool_window() {
    let dir = temp_workspace("columns");
    let mut state = new_state(&dir);
    {
        let mut c = state.controller.borrow_mut();
        c.open_file("src/alpha.rs").unwrap_or_else(|e| panic!("{e}"));
        c.open_file("src/beta.rs").unwrap_or_else(|e| panic!("{e}"));
    }
    state.shell.bottom.open = false;

    assert!(handle_platform_event(&mut state, &key_down(VK_E, MOD_CONTROL)));
    assert_eq!(state.shell.w6.recent_files.active_column, RecentFilesColumn::Files);

    // Left switches to Tool Windows column.
    assert!(handle_platform_event(&mut state, &key_down(VK_LEFT, 0)));
    assert_eq!(state.shell.w6.recent_files.active_column, RecentFilesColumn::ToolWindows);
    assert_eq!(TOOL_WINDOWS.len(), 6);

    // Move down to Problems (index 5) and press Enter.
    for _ in 0..5 {
        assert!(handle_platform_event(&mut state, &key_down(VK_DOWN, 0)));
    }
    assert_eq!(
        state.shell.w6.recent_files.selected_tool_entry().map(|t| t.panel),
        Some(PanelId::Problems)
    );
    assert!(handle_platform_event(&mut state, &key_down(VK_RETURN, 0)));
    assert!(!state.shell.w6.recent_files.open);
    assert!(state.shell.bottom.open);
    assert_eq!(state.shell.bottom.active, PanelId::Problems);

    // Right arrow switches back from Tool Windows to Files.
    assert!(handle_platform_event(&mut state, &key_down(VK_E, MOD_CONTROL)));
    assert!(handle_platform_event(&mut state, &key_down(VK_LEFT, 0)));
    assert!(handle_platform_event(&mut state, &key_down(VK_RIGHT, 0)));
    assert_eq!(state.shell.w6.recent_files.active_column, RecentFilesColumn::Files);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn instant_type_to_filter_filters_both_columns_and_delete_removes_mru_entry() {
    let dir = temp_workspace("filter-del");
    let mut state = new_state(&dir);
    {
        let mut c = state.controller.borrow_mut();
        c.open_file("src/alpha.rs").unwrap_or_else(|e| panic!("{e}"));
        c.open_file("src/beta.rs").unwrap_or_else(|e| panic!("{e}"));
        c.open_file("README.md").unwrap_or_else(|e| panic!("{e}"));
    }
    state.shell.w6.quick_open.mru.record_file("src/alpha.rs");
    state.shell.w6.quick_open.mru.record_file("src/beta.rs");
    state.shell.w6.quick_open.mru.record_file("README.md");

    open_recent_files(&mut state);
    assert!(handle_platform_event(&mut state, &text_input("pro")));
    assert_eq!(state.shell.w6.recent_files.query, "pro");
    let tool_labels: Vec<&str> = state
        .shell
        .w6
        .recent_files
        .filtered_tools()
        .iter()
        .map(|(_, t)| t.label)
        .collect();
    assert_eq!(tool_labels, vec!["Project", "Problems"]);
    assert!(state.shell.w6.recent_files.filtered_files().is_empty());
    assert_eq!(state.shell.w6.recent_files.active_column, RecentFilesColumn::ToolWindows);

    // Clear query via Backspace and remove beta.rs from MRU with Delete.
    for _ in 0..3 {
        assert!(handle_platform_event(&mut state, &key_down(VK_BACK, 0)));
    }
    assert!(state.shell.w6.recent_files.query.is_empty());
    assert!(handle_platform_event(&mut state, &key_down(VK_RIGHT, 0)));
    assert!(handle_platform_event(&mut state, &key_down(VK_DOWN, 0)));
    assert_eq!(
        state.shell.w6.recent_files.selected_file_path().as_deref(),
        Some("src/beta.rs")
    );
    assert!(handle_platform_event(&mut state, &key_down(VK_DELETE, 0)));
    assert!(state.shell.w6.recent_files.open, "Delete keeps dialog open");
    assert!(
        !state
            .shell
            .w6
            .recent_files
            .entries
            .iter()
            .any(|e| e.path == "src/beta.rs")
    );
    assert!(
        !state
            .shell
            .w6
            .quick_open
            .mru
            .ordered_files()
            .iter()
            .any(|p| p == "src/beta.rs")
    );

    // Escape closes cleanly without leaving shortcuts trapped.
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.shell.w6.recent_files.open);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn show_edited_files_only_filters_to_dirty_files_and_updates_impact_hash() {
    let dir = temp_workspace("edited-only");
    let mut state = new_state(&dir);
    {
        let mut c = state.controller.borrow_mut();
        c.open_file("src/alpha.rs").unwrap_or_else(|e| panic!("{e}"));
        c.insert_text_at_cursor("// dirty\n").unwrap_or_else(|e| panic!("{e}"));
        c.open_file("src/beta.rs").unwrap_or_else(|e| panic!("{e}"));
    }
    open_recent_files(&mut state);
    let hash_all = state.shell.w6.recent_files.impact_hash();
    assert_ne!(hash_all, 0);
    let all_paths: Vec<&str> = state
        .shell
        .w6
        .recent_files
        .filtered_files()
        .iter()
        .map(|(_, e)| e.path.as_str())
        .collect();
    assert!(
        all_paths.contains(&"src/alpha.rs") && all_paths.contains(&"src/beta.rs"),
        "expected src/alpha.rs and src/beta.rs in {all_paths:?}"
    );
    let mut dedup = all_paths.clone();
    dedup.sort_unstable();
    dedup.dedup();
    assert_eq!(dedup.len(), all_paths.len(), "no duplicate paths in {all_paths:?}");

    apply_recent_files_action(&mut state, RecentFilesAction::ToggleEditedOnly);
    let hash_edited = state.shell.w6.recent_files.impact_hash();
    assert_ne!(hash_all, hash_edited);
    let edited: Vec<&str> = state
        .shell
        .w6
        .recent_files
        .filtered_files()
        .iter()
        .map(|(_, e)| e.path.as_str())
        .collect();
    assert_eq!(edited, vec!["src/alpha.rs"]);

    apply_recent_files_action(&mut state, RecentFilesAction::Dismiss);
    assert!(!state.shell.w6.recent_files.open);
    assert_eq!(state.shell.w6.recent_files.impact_hash(), 0);
    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Debug)]
struct TestQueueHost {
    viewport: Size<Px>,
    events: std::collections::VecDeque<PlatformEvent>,
}

impl kpui::host::RuntimeHost for TestQueueHost {
    fn window_id(&self) -> Option<WindowId> { Some(WindowId::INVALID) }
    fn viewport(&self) -> Size<Px> { self.viewport }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor { kpui::prelude::ScaleFactor::STANDARD_1X }
    fn next_event(&mut self) -> Result<Option<PlatformEvent>, kpui::host::HostError> {
        Ok(self.events.pop_front())
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}
impl crate::fixture::host::HitTestHostExt for TestQueueHost {}

#[test]
fn recent_files_emission_renders_dialog_toggle_tool_windows_and_geometry() {
    let dir = temp_workspace("emit");
    let mut events = std::collections::VecDeque::new();
    events.push_back(key_down(VK_E, MOD_CONTROL));
    events.push_back(PlatformEvent::WindowDestroyed { window: WindowId::INVALID });
    let host = TestQueueHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        events,
    };
    let mut session = create_workbench_runtime(&WorkbenchSettings::new(), host, &dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.open_file("src/alpha.rs").unwrap_or_else(|e| panic!("{e}"));
        c.open_file("src/beta.rs").unwrap_or_else(|e| panic!("{e}"));
    }
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("pump: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));

    let (x, y, w, h) = dialog_geometry(1280.0, 820.0);
    assert!((w - RECENT_FILES_WIDTH_PX).abs() < 0.01 && (h - RECENT_FILES_HEIGHT_PX).abs() < 0.01);
    assert!(x >= 0.0 && y >= 0.0);

    let overlay_slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let (card_idx, _) = overlay_slots
        .iter()
        .enumerate()
        .find(|(_, s)| s.key == RECENT_FILES_CARD_KEY)
        .unwrap_or_else(|| panic!("missing recent files dialog card slot"));
    assert_eq!(
        session.runtime.kernel().committed_a11y(session.scopes.overlay, card_idx as u32),
        Some((SemanticRole::Dialog, "Recent Files"))
    );
    let has_edited_toggle = overlay_slots.iter().enumerate().any(|(idx, s)| {
        s.key == RECENT_FILES_CARD_KEY.child(1).child(3)
            && matches!(
                session.runtime.kernel().committed_a11y(session.scopes.overlay, idx as u32),
                Some((SemanticRole::CheckBox, "Show edited files only"))
            )
    });
    assert!(has_edited_toggle, "header must expose Show edited files only checkbox");
    assert!(overlay_slots.iter().any(|s| s.key == RECENT_FILES_CARD_KEY.child(3).child(1).child(10)));
    assert!(overlay_slots.iter().any(|s| s.key == RECENT_FILES_CARD_KEY.child(3).child(4).child(10)));
    let _ = NodeKey::from_str("kode/recent_files/card");
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recent_files_action_codec_round_trips_disjoint_from_row_indices() {
    for action in [
        RecentFilesAction::Dismiss,
        RecentFilesAction::ToggleEditedOnly,
        RecentFilesAction::ClearQuery,
        RecentFilesAction::SelectTool(0),
        RecentFilesAction::SelectTool(5),
        RecentFilesAction::SelectFile(0),
        RecentFilesAction::SelectFile(42),
    ] {
        assert_eq!(RecentFilesAction::decode(action.encode()), Some(action));
    }
    assert_eq!(RecentFilesAction::decode(0), None);
    assert_eq!(RecentFilesAction::decode(17), None);
}

fn slot_rect(
    session: &crate::fixture::WorkbenchSession<TestQueueHost>,
    snapshot: &kpui::runtime::DerivedFrameSnapshot,
    slots: &[kpui::prelude::Slot],
    key: NodeKey,
) -> kpui::types::Rect<kpui::types::DevicePx> {
    let idx = slots
        .iter()
        .position(|s| s.key == key)
        .unwrap_or_else(|| panic!("missing slot for key {key:?}"));
    let node_id = session
        .runtime
        .kernel()
        .committed_scope_node_id(session.scopes.overlay, idx)
        .unwrap_or_else(|| panic!("missing node id for key {key:?}"));
    snapshot
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == node_id)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("missing snapped bounds for key {key:?}"))
}

fn assert_recent_files_geometry(
    session: &crate::fixture::WorkbenchSession<TestQueueHost>,
    snapshot: &kpui::runtime::DerivedFrameSnapshot,
    slots: &[kpui::prelude::Slot],
) {
    let dialog = slot_rect(session, snapshot, slots, RECENT_FILES_CARD_KEY);
    let body_key = RECENT_FILES_CARD_KEY.child(3);
    let (left_key, div_key, right_key) = (body_key.child(1), body_key.child(2), body_key.child(4));
    let divider = slot_rect(session, snapshot, slots, div_key);
    let styles = session.runtime.style_table();
    let style_of = |key: NodeKey| {
        let s = slots.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("missing {key:?}"));
        styles.get(s.style).unwrap_or_else(|e| panic!("style {key:?}: {e}"))
    };
    assert_eq!(style_of(left_key).layout().display(), kpui::prelude::DisplayMode::FlexCol);
    assert_eq!(style_of(right_key).layout().display(), kpui::prelude::DisplayMode::FlexCol);
    assert_eq!(style_of(div_key).paint().background(), kpui::prelude::ColorVal::literal(crate::workbench_app::theme::DARK.divider));
    assert_eq!(divider.size.width.0, 1);
    let cb = slot_rect(session, snapshot, slots, RECENT_FILES_CARD_KEY.child(1).child(3).child(1));
    assert!((cb.size.width.0 - 16).abs() <= 1 && (cb.size.height.0 - 16).abs() <= 1);
    let (d_left, d_right) = (dialog.origin.x.0, dialog.origin.x.0 + dialog.size.width.0);
    let (d_top, d_bottom) = (dialog.origin.y.0, dialog.origin.y.0 + dialog.size.height.0);
    let mut prev_bottom = None;
    for idx in 0..6_u64 {
        let r = slot_rect(session, snapshot, slots, left_key.child(10 + idx));
        assert!(r.size.height.0 >= 25 && r.size.height.0 <= 27, "tool row {idx} height {:?}", r.size);
        if let Some(prev) = prev_bottom { assert!(r.origin.y.0 >= prev, "tool row {idx} overlap"); }
        assert!(r.origin.x.0 >= d_left && r.origin.x.0 + r.size.width.0 <= divider.origin.x.0);
        prev_bottom = Some(r.origin.y.0 + r.size.height.0);
    }
    prev_bottom = None;
    for idx in 0..3_u64 {
        let r = slot_rect(session, snapshot, slots, right_key.child(10 + idx));
        assert!(r.size.height.0 >= 25 && r.size.height.0 <= 27, "file row {idx} height {:?}", r.size);
        if let Some(prev) = prev_bottom { assert!(r.origin.y.0 >= prev, "file row {idx} overlap"); }
        assert!(r.origin.x.0 >= divider.origin.x.0 + divider.size.width.0 && r.origin.x.0 + r.size.width.0 <= d_right);
        prev_bottom = Some(r.origin.y.0 + r.size.height.0);
    }
    let scrim_key = NodeKey::from_str("kode/recent_files/scrim");
    for (idx, s) in slots.iter().enumerate() {
        let Some(id) = session.runtime.kernel().committed_scope_node_id(session.scopes.overlay, idx) else { continue };
        let Some((_, r)) = snapshot.snapped_bounds().iter().find(|(nid, _)| *nid == id) else { continue };
        if s.key == RECENT_FILES_CARD_KEY || s.key == scrim_key || r.size.width.0 == 0 || r.size.height.0 == 0 { continue; }
        assert!(
            r.origin.x.0 >= d_left - 1 && r.origin.y.0 >= d_top - 1
                && r.origin.x.0 + r.size.width.0 <= d_right + 1 && r.origin.y.0 + r.size.height.0 <= d_bottom + 1,
            "overlay slot {:?} escaped dialog rect {dialog:?}: {r:?}", s.key
        );
    }
}

#[test]
fn recent_files_derived_snapshot_stacks_columns_vertically_without_overflow() {
    let dir = temp_workspace("geometry");
    std::fs::write(dir.join("demo.rs"), "pub fn demo() {}\n").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(dir.join("utils.rs"), "pub fn helper() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let mut events = std::collections::VecDeque::new();
    events.push_back(key_down(VK_E, MOD_CONTROL));
    events.push_back(PlatformEvent::WindowDestroyed { window: WindowId::INVALID });
    let host = TestQueueHost { viewport: Size::new(Px(1280.0), Px(820.0)), events };
    let mut session = create_workbench_runtime(&WorkbenchSettings::new(), host, &dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        for p in ["README.md", "utils.rs", "demo.rs"] { c.open_file(p).unwrap_or_else(|e| panic!("{e}")); }
    }
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("pump: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let (scopes, palette) = (session.scopes.all(), state.0.shell.theme.palette());
    let input = kpui::runtime::CommittedFrameInput::new(
        session.runtime.kernel(), &scopes, session.runtime.style_table(), &palette,
        Size::new(Px(1280.0), Px(820.0)), kpui::prelude::ScaleFactor::STANDARD_1X,
    );
    let snapshot = kpui::runtime::FramePipeline::default()
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot failed: {e}"));
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    assert_recent_files_geometry(&session, &snapshot, slots);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
