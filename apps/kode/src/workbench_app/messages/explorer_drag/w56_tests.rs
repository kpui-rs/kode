// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 56 tests for multi-select `DnD` move, ghost badges, split rebinding, and delete safety.

use std::cell::RefCell;
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::TrashOutcome;
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, WindowId};

use super::{
    encode_drag_begin, encode_drag_hover, encode_drag_release, reduce_explorer_drag,
    update_drag_pointer,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::explorer_ops::ExplorerBatchTrashOutcome;
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::emit::project::explorer::drag_ghost::{
    DragGhostMode, DragGhostSnapshot, DropHoverValidity, drag_ghost_colors,
    drag_ghost_impact_hash, format_drag_ghost_label, set_drag_ghost_mirror,
    set_trash_batch_mirror, snapshot_drag_ghost, snapshot_trash_batch,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::theme::UiTheme;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w56-explorer-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_state(root: &Path) -> WorkbenchState {
    let controller = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("wb: {e}"));
    let win_gen = NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
    WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::new(1, win_gen))
}

fn make_session(root: &Path) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init: {e}"))
}

#[test]
fn multi_select_drag_moves_deduplicated_roots_to_folder_and_root_with_success_toast() {
    let tmp = Scratch::new("multi-move");
    fs::create_dir_all(tmp.0.join("src/sub")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(tmp.0.join("dst")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("src/sub/child.rs"), "pub fn c() {}\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("note.md"), "# note\n").unwrap_or_else(|e| panic!("{e}"));

    let mut state = make_state(&tmp.0);
    {
        let mut c = state.controller.borrow_mut();
        c.select_explorer_path("src".to_owned());
        c.explorer_mut_toggle_select("src/sub/child.rs");
        c.explorer_mut_toggle_select("note.md");
    }
    let src_id = state.paths.borrow_mut().intern("src");
    let dst_id = state.paths.borrow_mut().intern("dst");
    let root_id = state.paths.borrow_mut().intern("");

    // Drag parent+descendant+sibling: deduplicates `src/sub/child.rs` under `src` (2 roots).
    reduce_explorer_drag(&mut state, encode_drag_begin(src_id)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(state.controller.borrow().explorer_ops().drag_sources(), &["note.md", "src"]);
    assert_eq!(snapshot_drag_ghost().map(|g| g.count), Some(2));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));

    assert!(snapshot_drag_ghost().is_none());
    assert!(tmp.0.join("dst/src/sub/child.rs").exists());
    assert!(tmp.0.join("dst/note.md").exists());
    assert!(!tmp.0.join("src").exists());
    assert!(!tmp.0.join("note.md").exists());
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].severity, ToastSeverity::Success);
    assert!(toasts[0].body.contains("2") && toasts[0].body.contains("dst"), "got {:?}", toasts[0].body);

    // Selection tracks moved destination paths cleanly.
    let sel = state.controller.borrow().explorer_selected_paths();
    assert!(sel.contains(&"dst/src".to_owned()), "got {sel:?}");
    assert!(sel.contains(&"dst/note.md".to_owned()), "got {sel:?}");

    // Drag single moved file back to workspace root (`""`) after narrowing selection to one item.
    state.controller.borrow_mut().select_explorer_path("dst/note.md".to_owned());
    let moved_note_id = state.paths.borrow_mut().intern("dst/note.md");
    reduce_explorer_drag(&mut state, encode_drag_begin(moved_note_id))
        .unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(root_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));
    assert!(tmp.0.join("note.md").exists() && !tmp.0.join("dst/note.md").exists());
    let notice = state.shell.notice.as_deref().unwrap_or("");
    assert!(notice.contains("note.md"), "expected single-file move notice, got {notice:?}");
}

#[test]
fn invalid_drops_reject_self_cycle_same_parent_and_collision_with_warning_toast() {
    let tmp = Scratch::new("guards");
    fs::create_dir_all(tmp.0.join("src/nested")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(tmp.0.join("dst")).unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("src/dup.rs"), "SOURCE").unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("dst/dup.rs"), "DEST_KEEP").unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("other.rs"), "OTHER").unwrap_or_else(|e| panic!("{e}"));

    let mut state = make_state(&tmp.0);
    let src_id = state.paths.borrow_mut().intern("src");
    let nested_id = state.paths.borrow_mut().intern("src/nested");
    let dup_id = state.paths.borrow_mut().intern("src/dup.rs");
    let dst_id = state.paths.borrow_mut().intern("dst");

    // 1. Multi-select self-drop (`["other.rs", "src"]` dropped onto `"src"`).
    {
        let mut c = state.controller.borrow_mut();
        c.select_explorer_path("src".to_owned());
        c.explorer_mut_toggle_select("other.rs");
    }
    reduce_explorer_drag(&mut state, encode_drag_begin(src_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(src_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));
    assert!(tmp.0.join("other.rs").exists());
    assert!(state.shell.notifications.visible_toasts().0.iter().any(|t| t.severity == ToastSeverity::Warning));

    // 2. Folder into its own descendant (cycle guard).
    state.shell.notifications = Default::default();
    state.controller.borrow_mut().select_explorer_path("src".to_owned());
    reduce_explorer_drag(&mut state, encode_drag_begin(src_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(nested_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));
    assert!(tmp.0.join("src/nested").is_dir());
    assert_eq!(state.shell.notifications.visible_toasts().0[0].severity, ToastSeverity::Warning);

    // 3. Same-parent drop (`src/dup.rs` dragged onto `src`).
    state.shell.notifications = Default::default();
    state.controller.borrow_mut().select_explorer_path("src/dup.rs".to_owned());
    reduce_explorer_drag(&mut state, encode_drag_begin(dup_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(src_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));
    assert!(tmp.0.join("src/dup.rs").exists());
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert_eq!(toasts.len(), 1, "same-parent drag must show warning toast");
    assert_eq!(toasts[0].severity, ToastSeverity::Warning);

    // 4. Target name collision must not overwrite destination file.
    state.shell.notifications = Default::default();
    reduce_explorer_drag(&mut state, encode_drag_begin(dup_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dst_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(fs::read_to_string(tmp.0.join("dst/dup.rs")).unwrap_or_default(), "DEST_KEEP");
    assert_eq!(fs::read_to_string(tmp.0.join("src/dup.rs")).unwrap_or_default(), "SOURCE");
    assert_eq!(state.shell.notifications.visible_toasts().0[0].severity, ToastSeverity::Warning);
}

#[test]
fn drag_ghost_badge_renders_in_headless_tree_and_uses_theme_colors() {
    set_drag_ghost_mirror(None);
    let empty_hash = drag_ghost_impact_hash();
    let single_move = DragGhostSnapshot::from_sources(
        &["src/main.rs".to_owned()],
        DragGhostMode::Move,
        Some((40.0, 120.0)),
        DropHoverValidity::Valid,
    )
    .unwrap_or_else(|| panic!("expected snapshot"));
    assert_eq!(format_drag_ghost_label(&single_move), "Moving main.rs");
    let multi_copy = DragGhostSnapshot::from_sources(
        &["a.rs".to_owned(), "b.rs".to_owned()],
        DragGhostMode::Copy,
        Some((40.0, 120.0)),
        DropHoverValidity::Valid,
    )
    .unwrap_or_else(|| panic!("expected snapshot"));
    assert_eq!(format_drag_ghost_label(&multi_copy), "Copying 2 items");

    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        assert_eq!(drag_ghost_colors(DropHoverValidity::Valid, DragGhostMode::Move, colors).1, colors.accent);
        assert_eq!(drag_ghost_colors(DropHoverValidity::Valid, DragGhostMode::Copy, colors).1, colors.git_a);
        assert_eq!(drag_ghost_colors(DropHoverValidity::Invalid, DragGhostMode::Move, colors).1, colors.err);
    }

    let tmp = Scratch::new("ghost-emit");
    fs::write(tmp.0.join("a.rs"), "pub fn a() {}\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("b.rs"), "pub fn b() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let mut session = make_session(&tmp.0);
    {
        let mut c = session.controller.borrow_mut();
        c.select_explorer_path("a.rs".to_owned());
        c.explorer_mut_toggle_select("b.rs");
    }
    let a_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("a.rs");
    let _ = session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_begin(a_id)));
    {
        let mut st = make_state(&tmp.0);
        let _ = update_drag_pointer(&mut st, 48.0, 130.0, false);
        set_drag_ghost_mirror(DragGhostSnapshot::from_sources(
            &["a.rs".to_owned(), "b.rs".to_owned()],
            DragGhostMode::Move,
            Some((48.0, 130.0)),
            DropHoverValidity::Valid,
        ));
    }
    assert_ne!(drag_ghost_impact_hash(), empty_hash);
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
    let left_scope = session.scopes.left;
    let slots = session.runtime.kernel().committed_scope_slots(left_scope).unwrap_or(&[]);
    let ghost_labels: Vec<String> = slots
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| match session.runtime.kernel().committed_a11y(left_scope, idx as u32) {
            Some((SemanticRole::Tooltip, label)) => Some(label.to_owned()),
            _ => None,
        })
        .collect();
    assert!(
        ghost_labels.iter().any(|l| l == "Moving 2 items"),
        "expected drag ghost Tooltip a11y label, got {ghost_labels:?}"
    );
    let _ = session.dispatch_message(WorkbenchMsg::ExplorerDrag(encode_drag_release()));
    assert!(snapshot_drag_ghost().is_none());
}

#[test]
fn folder_move_and_inline_rename_rebind_dirty_tabs_and_undo_across_split_panes() {
    let tmp = Scratch::new("split-rebind");
    fs::create_dir_all(tmp.0.join("pkg/sub")).unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(tmp.0.join("dest")).unwrap_or_else(|e| panic!("{e}"));
    let body = (0..40).map(|i| format!("let v{i} = {i};\n")).collect::<String>();
    fs::write(tmp.0.join("pkg/sub/mod.rs"), &body).unwrap_or_else(|e| panic!("{e}"));

    let mut state = make_state(&tmp.0);
    let (primary_vid, secondary_vid, saved_cursor, saved_scroll) = {
        let mut c = state.controller.borrow_mut();
        let _ = c.open_file("pkg/sub/mod.rs").unwrap_or_else(|e| panic!("{e}"));
        let pvid = c.active_view_id().unwrap_or_else(|| panic!("missing primary view"));
        c.split_layout_mut().open_view_in_group(EditorGroupId::Primary, pvid);
        c.split_right().unwrap_or_else(|e| panic!("{e}"));
        let svid = c.split_layout_mut().active_view_in(EditorGroupId::Secondary).unwrap_or_else(|| panic!("missing secondary view"));
        c.jump_to_line_col(10, 1);
        c.scroll_active_vertical(6);
        c.insert_text_at_cursor("// UNSAVED_SPLIT_EDIT\n").unwrap_or_else(|e| panic!("{e}"));
        let v = c.view();
        let vs = c.active_view_state();
        (pvid, svid, (v.cursor_line, v.cursor_column), vs.scroll_line)
    };

    // Move parent folder `pkg` into `dest/pkg`.
    let pkg_id = state.paths.borrow_mut().intern("pkg");
    let dest_id = state.paths.borrow_mut().intern("dest");
    reduce_explorer_drag(&mut state, encode_drag_begin(pkg_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_hover(dest_id)).unwrap_or_else(|e| panic!("{e}"));
    reduce_explorer_drag(&mut state, encode_drag_release()).unwrap_or_else(|e| panic!("{e}"));

    // Inline F2 rename on `dest/pkg/sub` -> `dest/pkg/inner`.
    {
        let mut c = state.controller.borrow_mut();
        let g = c.workspace_gen();
        c.explorer_ops_mut().begin_inline_rename("dest/pkg/sub", true, g).unwrap_or_else(|e| panic!("{e}"));
    }
    state.shell.w6.explorer_rename_prompt = Some(("dest/pkg/sub".to_owned(), "inner".to_owned()));
    crate::workbench_app::messages::explorer_tabs_ops::confirm_explorer_rename(&mut state)
        .unwrap_or_else(|e| panic!("{e}"));

    let mut c = state.controller.borrow_mut();
    let expected = "dest/pkg/inner/mod.rs";
    assert_eq!(c.active_relative_path(), expected);
    assert_eq!(c.split_layout_mut().primary.active_view, Some(primary_vid));
    assert_eq!(c.split_layout_mut().secondary.active_view, Some(secondary_vid));
    let active = c.active_tab().unwrap_or_else(|| panic!("active tab missing"));
    assert!(active.buffer().is_dirty());
    assert!(active.buffer().read_text().unwrap_or_default().contains("// UNSAVED_SPLIT_EDIT\n"));
    let v = c.view();
    assert_eq!((v.cursor_line, v.cursor_column), saved_cursor);
    assert_eq!(c.active_view_state().scroll_line, saved_scroll);
    let file_tabs: Vec<_> = v.tabs.iter().filter(|t| t.path != "Welcome").collect();
    assert_eq!(file_tabs.len(), 2, "expected both split views open: {:?}", v.tabs);
    assert!(file_tabs.iter().all(|t| t.path == expected), "all split tabs must rebind: {:?}", v.tabs);

    // Undo history remains intact after both folder move and folder rename.
    assert!(c.undo_active().unwrap_or_else(|e| panic!("undo: {e}")));
    let undone_text = c.active_tab().unwrap_or_else(|| panic!("active tab")).buffer().read_text().unwrap_or_default();
    assert!(!undone_text.contains("// UNSAVED_SPLIT_EDIT\n"));
    assert_eq!(c.active_relative_path(), expected);
}

#[test]
fn multi_item_trash_confirm_modal_and_split_tab_cleanup_are_safe() {
    set_trash_batch_mirror(Vec::new());
    let tmp = Scratch::new("multi-trash");
    fs::write(tmp.0.join("clean.rs"), "pub fn clean() {}\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("dirty.rs"), "pub fn dirty() {}\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("c.rs"), "pub fn c() {}\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(tmp.0.join("d.rs"), "pub fn d() {}\n").unwrap_or_else(|e| panic!("{e}"));

    let mut session = make_session(&tmp.0);
    let batch = vec!["clean.rs".to_owned(), "dirty.rs".to_owned(), "c.rs".to_owned(), "d.rs".to_owned()];
    let ws_gen = {
        let mut c = session.controller.borrow_mut();
        let _ = c.open_file("clean.rs").unwrap_or_else(|e| panic!("{e}"));
        let _ = c.open_file("dirty.rs").unwrap_or_else(|e| panic!("{e}"));
        c.insert_text_at_cursor("// keep unsaved\n").unwrap_or_else(|e| panic!("{e}"));
        let g = c.workspace_gen();
        c.explorer_ops_mut().request_trash_batch(&batch, g).unwrap_or_else(|e| panic!("{e}"));
        c.select_explorer_path("clean.rs".to_owned());
        c.explorer_mut_toggle_select("dirty.rs");
        g
    };
    let clean_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("clean.rs");
    set_trash_batch_mirror(batch.clone());
    let _ = session.dispatch_message(WorkbenchMsg::OpenExplorerMenu(clean_id));
    let _ = session.dispatch_message(WorkbenchMsg::ExplorerMenuAction(
        crate::explorer::ops::ExplorerMenuAction::Trash as u64,
    ));
    // Re-apply batch mirror since single-target context menu Trash clears it.
    set_trash_batch_mirror(batch.clone());
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));

    let overlay = session.scopes.overlay;
    let slots = session.runtime.kernel().committed_scope_slots(overlay).unwrap_or(&[]);
    let dialogs: Vec<String> = slots
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| match session.runtime.kernel().committed_a11y(overlay, idx as u32) {
            Some((SemanticRole::Dialog, title)) => Some(title.to_owned()),
            _ => None,
        })
        .collect();
    assert!(dialogs.iter().any(|t| t == "Delete 4 selected items?"), "got dialogs: {dialogs:?}");
    let texts: Vec<String> = slots
        .iter()
        .filter_map(|slot| session.runtime.kernel().committed_text(overlay, slot).map(str::to_owned))
        .collect();
    assert!(texts.iter().any(|t| t.contains("clean.rs, dirty.rs, c.rs")), "missing preview in {texts:?}");

    // Cancel clears both modal state and mirror without touching disk.
    session.dispatch_message(WorkbenchMsg::ExplorerTrashCancel).unwrap_or_else(|e| panic!("{e}"));
    assert!(snapshot_trash_batch().is_empty());
    assert!(tmp.0.join("clean.rs").exists());

    // Confirming batch trash closes clean open views, keeps dirty buffer alive without panic/prompt.
    let mut expected_batch = batch.clone();
    expected_batch.sort();
    {
        let mut c = session.controller.borrow_mut();
        c.explorer_ops_mut().request_trash_batch(&batch, ws_gen).unwrap_or_else(|e| panic!("{e}"));
        let outcome = c.attempt_explorer_trash_batch_with(ws_gen, |_| TrashOutcome::Trashed);
        assert_eq!(outcome, ExplorerBatchTrashOutcome::Trashed(expected_batch));
        let open_paths: Vec<String> = c
            .registry_view_ids()
            .into_iter()
            .filter_map(|vid| c.display_path_for_view(vid))
            .collect();
        assert!(!open_paths.contains(&"clean.rs".to_owned()), "clean tab must close: {open_paths:?}");
        assert!(open_paths.contains(&"dirty.rs".to_owned()), "dirty tab must stay open: {open_paths:?}");
        assert!(c.pending_close_tab().is_none(), "delete must not leave a stale dirty close prompt");
        assert!(c.explorer_selected_paths().is_empty(), "deleted entries must be cleared from selection");
    }
}
