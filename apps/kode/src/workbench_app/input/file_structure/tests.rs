// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and `DerivedFrameSnapshot` layout tests for `Structure` dock and `Ctrl+F12` File Structure.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::platform::PlatformEvent;
use kpui::prelude::{DisplayMode, NodeKey, Px, SemanticRole, Size, WindowId};

use super::*;
use crate::fixture::create_workbench_runtime;
use crate::workbench_app::WorkbenchSettings;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::overlays::file_structure::{
    FILE_STRUCTURE_CARD_KEY, FILE_STRUCTURE_HEIGHT_PX, FILE_STRUCTURE_SCRIM_KEY,
    FILE_STRUCTURE_WIDTH_PX, dialog_geometry,
};
use crate::workbench_app::emit::statusbar::actions::StatusbarMsg;
use crate::workbench_app::input::{MOD_ALT, MOD_CONTROL, VK_ESCAPE, handle_platform_event};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::PanelId;

const VK_7: u32 = 0x37;
static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

const SAMPLE_RUST: &str = "\
pub mod core_mod {
}

pub struct ZebraConfig {
    pub value: u32,
}

impl ZebraConfig {
    pub fn build() -> Self {
        Self { value: 1 }
    }
}

pub enum AlphaKind {
    One,
    Two,
}

pub trait Runner {
    fn run(&self);
}

pub const MAX_ITEMS: usize = 64;

pub fn alpha_entry() {
    let _ = MAX_ITEMS;
}
";

fn temp_workspace(tag: &str, file_name: &str, body: &str) -> std::path::PathBuf {
    let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-w39-structure-{tag}-{}-{id}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(dir.join(file_name), body).unwrap_or_else(|e| panic!("write: {e}"));
    dir
}

fn new_state(dir: &std::path::Path, file_name: &str) -> WorkbenchState {
    let mut wb = KodeWorkbench::new(dir).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file(file_name).unwrap_or_else(|e| panic!("open: {e}"));
    let _ = wb.flush_deferred_analysis();
    wb.set_viewport_metrics(10, 80);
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
fn ctrl_f12_opens_filters_sorts_jumps_centered_and_escapes_cleanly() {
    let dir = temp_workspace("popup-flow", "demo.rs", SAMPLE_RUST);
    let mut state = new_state(&dir, "demo.rs");

    assert!(handle_platform_event(&mut state, &key_down(VK_F12, MOD_CONTROL)));
    assert!(state.shell.w6.file_structure.open);
    assert!(!state.shell.w6.quick_open.open, "Ctrl+F12 must open dedicated File Structure popup");
    assert_eq!(state.shell.w6.file_structure.file_name, "demo.rs");
    assert!(state.shell.w6.file_structure.entries.len() >= 6);
    assert_ne!(state.shell.w6.file_structure.impact_hash(), 0);

    // Filter live case-insensitively.
    assert!(handle_platform_event(&mut state, &text_input("ALPHA")));
    let filtered = state.shell.w6.file_structure.filtered_entries();
    assert!(!filtered.is_empty());
    assert!(filtered.iter().all(|e| e.name.to_ascii_lowercase().contains("alpha")));
    let hash_filtered = state.shell.w6.file_structure.impact_hash();

    // Clear query and toggle alphabetical sort.
    apply_file_structure_action(&mut state, FileStructureAction::ClearQuery);
    assert_ne!(state.shell.w6.file_structure.impact_hash(), hash_filtered);
    apply_file_structure_action(&mut state, FileStructureAction::ToggleSort);
    let sorted_names: Vec<&str> = state
        .shell
        .w6
        .file_structure
        .filtered_entries()
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    let mut expected = sorted_names.clone();
    expected.sort_by_key(|name| name.to_ascii_lowercase());
    assert_eq!(sorted_names, expected, "alphabetical sort must order case-insensitively");

    // Select `alpha_entry` (line > 20) via keyboard filter + Enter and verify centered jump.
    assert!(handle_platform_event(&mut state, &text_input("alpha_entry")));
    let target_line = state
        .shell
        .w6
        .file_structure
        .selected_entry()
        .map_or(0, |e| e.line);
    assert!(target_line >= 20, "expected alpha_entry near end of file, got {target_line}");
    assert!(handle_platform_event(&mut state, &key_down(VK_RETURN, 0)));
    assert!(!state.shell.w6.file_structure.open);
    assert_eq!(state.shell.w6.file_structure.impact_hash(), 0);
    assert_eq!(state.controller.borrow().cursor_line_1based() as u64, target_line);
    assert!(
        state.controller.borrow().active_view_state().scroll_line > 0,
        "jumping near file bottom must scroll and center viewport"
    );

    // Reopen and verify Escape closes cleanly without trapping shortcuts.
    assert!(handle_platform_event(&mut state, &key_down(VK_F12, MOD_CONTROL)));
    assert!(state.shell.w6.file_structure.open);
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.shell.w6.file_structure.open);
    assert!(handle_platform_event(&mut state, &key_down(VK_7, MOD_ALT)));
    assert!(state.shell.right.open && state.shell.right.active == PanelId::Outline);

    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_structure_action_codec_round_trips_disjoint_from_row_indices() {
    for action in [
        FileStructureAction::Dismiss,
        FileStructureAction::ClearQuery,
        FileStructureAction::ToggleSort,
        FileStructureAction::SelectRow(0),
        FileStructureAction::SelectRow(25),
    ] {
        assert_eq!(FileStructureAction::decode(action.encode()), Some(action));
    }
    assert_eq!(FileStructureAction::decode(0), None);
    assert_eq!(FileStructureAction::decode(12), None);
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

fn slot_rect(
    session: &crate::fixture::WorkbenchSession<TestQueueHost>,
    snapshot: &kpui::runtime::DerivedFrameSnapshot,
    scope: kpui::prelude::ScopeId,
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
        .committed_scope_node_id(scope, idx)
        .unwrap_or_else(|| panic!("missing node id for key {key:?}"));
    snapshot
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == node_id)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("missing snapped bounds for key {key:?}"))
}

fn assert_file_structure_bounds(
    session: &crate::fixture::WorkbenchSession<TestQueueHost>,
    snapshot: &kpui::runtime::DerivedFrameSnapshot,
    slots: &[kpui::prelude::Slot],
    visible_count: usize,
) {
    let list_key = FILE_STRUCTURE_CARD_KEY.child(3);
    let dialog = slot_rect(session, snapshot, session.scopes.overlay, slots, FILE_STRUCTURE_CARD_KEY);
    let (d_left, d_right) = (dialog.origin.x.0, dialog.origin.x.0 + dialog.size.width.0);
    let (d_top, d_bottom) = (dialog.origin.y.0, dialog.origin.y.0 + dialog.size.height.0);
    let mut prev_bottom = None;
    for idx in 0..visible_count as u64 {
        let r = slot_rect(session, snapshot, session.scopes.overlay, slots, list_key.child(10 + idx));
        assert!(r.size.height.0 >= 25 && r.size.height.0 <= 27, "row {idx} height {:?}", r.size);
        if let Some(prev) = prev_bottom {
            assert!(r.origin.y.0 >= prev, "symbol row {idx} overlaps previous row ({} < {prev})", r.origin.y.0);
        }
        assert!(
            r.origin.x.0 >= d_left && r.origin.x.0 + r.size.width.0 <= d_right,
            "symbol row {idx} escapes horizontal dialog bounds"
        );
        prev_bottom = Some(r.origin.y.0 + r.size.height.0);
    }
    for (idx, s) in slots.iter().enumerate() {
        let Some(id) = session.runtime.kernel().committed_scope_node_id(session.scopes.overlay, idx) else {
            continue;
        };
        let Some((_, r)) = snapshot.snapped_bounds().iter().find(|(nid, _)| *nid == id) else {
            continue;
        };
        if s.key == FILE_STRUCTURE_CARD_KEY || s.key == FILE_STRUCTURE_SCRIM_KEY || r.size.width.0 == 0 || r.size.height.0 == 0 {
            continue;
        }
        assert!(
            r.origin.x.0 >= d_left - 1 && r.origin.y.0 >= d_top - 1
                && r.origin.x.0 + r.size.width.0 <= d_right + 1 && r.origin.y.0 + r.size.height.0 <= d_bottom + 1,
            "overlay slot {:?} escaped dialog rect {dialog:?}: {r:?}",
            s.key
        );
    }
}

#[test]
fn file_structure_derived_snapshot_stacks_rows_vertically_without_overflow() {
    let dir = temp_workspace("popup-geom", "demo.rs", SAMPLE_RUST);
    let mut events = std::collections::VecDeque::new();
    events.push_back(key_down(VK_F12, MOD_CONTROL));
    events.push_back(PlatformEvent::WindowDestroyed { window: WindowId::INVALID });
    let host = TestQueueHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        events,
    };
    let mut session = create_workbench_runtime(&WorkbenchSettings::new(), host, &dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.open_file("demo.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let _ = c.flush_deferred_analysis();
    }
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("pump: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let (x, y, w, h) = dialog_geometry(1280.0, 820.0);
    assert!((w - FILE_STRUCTURE_WIDTH_PX).abs() < 0.01 && (h - FILE_STRUCTURE_HEIGHT_PX).abs() < 0.01);
    assert!(x >= 0.0 && y >= 0.0);

    let state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let (scopes, palette) = (session.scopes.all(), state.0.shell.theme.palette());
    let input = kpui::runtime::CommittedFrameInput::new(
        session.runtime.kernel(),
        &scopes,
        session.runtime.style_table(),
        &palette,
        Size::new(Px(1280.0), Px(820.0)),
        kpui::prelude::ScaleFactor::STANDARD_1X,
    );
    let snapshot = kpui::runtime::FramePipeline::default()
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot: {e}"));
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let card_idx = slots
        .iter()
        .position(|s| s.key == FILE_STRUCTURE_CARD_KEY)
        .unwrap_or_else(|| panic!("missing file structure dialog card"));
    assert_eq!(
        session.runtime.kernel().committed_a11y(session.scopes.overlay, card_idx as u32),
        Some((SemanticRole::Dialog, "File Structure"))
    );
    let list_key = FILE_STRUCTURE_CARD_KEY.child(3);
    let list_slot = slots.iter().find(|s| s.key == list_key).unwrap_or_else(|| panic!("missing list body"));
    let list_style = session.runtime.style_table().get(list_slot.style).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(list_style.layout().display(), DisplayMode::FlexCol, "symbol list must stack vertically");
    let visible_count = state
        .0
        .shell
        .w6
        .file_structure
        .filtered_entries()
        .len()
        .min(MAX_VISIBLE_SYMBOL_ROWS);
    assert!(visible_count >= 5, "expected >= 5 symbol rows, got {visible_count}");
    assert_file_structure_bounds(&session, &snapshot, slots, visible_count);
    let _ = state;
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

fn outline_row_labels(
    session: &crate::fixture::WorkbenchSession<TestQueueHost>,
    slots: &[kpui::prelude::Slot],
    outline_key: NodeKey,
    limit: u64,
) -> Vec<String> {
    (0..limit)
        .filter_map(|slot| {
            let idx = slots.iter().position(|s| s.key == outline_key.child(10 + slot))?;
            let (_, label) = session.runtime.kernel().committed_a11y(session.scopes.right, idx as u32)?;
            Some(label.to_owned())
        })
        .collect()
}

#[test]
fn structure_right_dock_renders_symbols_sort_sync_and_empty_state() {
    let dir = temp_workspace("dock-geom", "demo.rs", SAMPLE_RUST);
    let mut events = std::collections::VecDeque::new();
    events.push_back(key_down(VK_7, MOD_ALT));
    events.push_back(PlatformEvent::WindowDestroyed { window: WindowId::INVALID });
    let host = TestQueueHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        events,
    };
    let mut session = create_workbench_runtime(&WorkbenchSettings::new(), host, &dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.open_file("demo.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let _ = c.flush_deferred_analysis();
        c.jump_to_line_col(25, 0);
    }
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("pump: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let outline_key = NodeKey::from_str("kode/outline");
    let right_slots = session.runtime.kernel().committed_scope_slots(session.scopes.right).unwrap_or(&[]);
    let source_labels = outline_row_labels(&session, right_slots, outline_key, 12);
    assert!(source_labels.len() >= 5, "expected >= 5 Rust symbols, got {source_labels:?}");
    assert!(source_labels.iter().any(|l| l.contains("ZebraConfig")));
    assert!(source_labels.iter().any(|l| l.contains("AlphaKind")));
    let first_style = right_slots.iter().find(|s| s.key == outline_key.child(10)).map(|s| s.style);
    let active_pos = source_labels
        .iter()
        .position(|l| l.contains("alpha_entry"))
        .unwrap_or_else(|| panic!("alpha_entry row missing"));
    let active_style = right_slots
        .iter()
        .find(|s| s.key == outline_key.child(10 + active_pos as u64))
        .map(|s| s.style);
    assert_ne!(first_style, active_style, "enclosing symbol row must have selected highlight");

    let decoded = StatusbarMsg::decode(StatusbarMsg::OutlineToggleSort.encode());
    assert_eq!(decoded, StatusbarMsg::OutlineToggleSort);
    session
        .runtime
        .dispatch_message(WorkbenchMsg::Statusbar(decoded))
        .unwrap_or_else(|e| panic!("toggle sort: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild sorted: {e}"));
    let sorted_slots = session.runtime.kernel().committed_scope_slots(session.scopes.right).unwrap_or(&[]);
    let sorted_names: Vec<String> = outline_row_labels(&session, sorted_slots, outline_key, source_labels.len() as u64)
        .into_iter()
        .map(|label| {
            let without_kind = label.split_once(' ').map_or(label.as_str(), |(_, rest)| rest);
            without_kind.split_once(':').map_or(without_kind, |(n, _)| n).to_ascii_lowercase()
        })
        .collect();
    let mut expected_sorted = sorted_names.clone();
    expected_sorted.sort();
    assert_eq!(sorted_names, expected_sorted, "Structure dock must sort alphabetically");

    let empty_dir = temp_workspace("dock-empty", "notes.txt", "just plain text\n");
    let empty_host = TestQueueHost { viewport: Size::new(Px(1280.0), Px(820.0)), events: std::collections::VecDeque::new() };
    let mut empty_session = create_workbench_runtime(&WorkbenchSettings::new(), empty_host, &empty_dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("empty runtime: {e}"));
    {
        let mut c = empty_session.controller.borrow_mut();
        c.open_file("notes.txt").unwrap_or_else(|e| panic!("open notes: {e}"));
        let _ = c.flush_deferred_analysis();
    }
    empty_session
        .runtime
        .dispatch_message(WorkbenchMsg::ToggleRightPanel(PanelId::Outline))
        .unwrap_or_else(|e| panic!("open outline: {e}"));
    empty_session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild empty: {e}"));
    let empty_slots = empty_session.runtime.kernel().committed_scope_slots(empty_session.scopes.right).unwrap_or(&[]);
    assert!(empty_slots.iter().any(|s| s.key == outline_key.child(1)));

    drop(empty_session);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty_dir);
}

#[test]
fn structure_and_file_structure_render_cleanly_in_light_theme() {
    let dir = temp_workspace("light-theme", "demo.rs", SAMPLE_RUST);
    let mut events = std::collections::VecDeque::new();
    events.push_back(key_down(VK_7, MOD_ALT));
    events.push_back(key_down(VK_F12, MOD_CONTROL));
    events.push_back(PlatformEvent::WindowDestroyed { window: WindowId::INVALID });
    let host = TestQueueHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        events,
    };
    let mut session = create_workbench_runtime(&WorkbenchSettings::new(), host, &dir, WindowId::INVALID)
        .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let mut c = session.controller.borrow_mut();
        c.open_file("demo.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let _ = c.flush_deferred_analysis();
    }
    session
        .runtime
        .dispatch_message(WorkbenchMsg::SetTheme(crate::workbench_app::theme::UiTheme::Light))
        .unwrap_or_else(|e| panic!("light theme: {e}"));
    session.runtime.run_until_close().unwrap_or_else(|e| panic!("pump: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));
    let right_slots = session.runtime.kernel().committed_scope_slots(session.scopes.right).unwrap_or(&[]);
    let overlay_slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    assert!(right_slots.iter().any(|s| s.key == NodeKey::from_str("kode/outline").child(10)));
    assert!(overlay_slots.iter().any(|s| s.key == FILE_STRUCTURE_CARD_KEY.child(3).child(10)));
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
