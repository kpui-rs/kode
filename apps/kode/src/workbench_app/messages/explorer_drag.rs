// @author kongweiguang
#![deny(unsafe_code)]

//! Route payload codecs and reducer dispatch for Explorer drag-and-drop moves.

use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_core::workspace::FileOpLifecycle;

use super::WorkbenchState;
use crate::explorer::ops::DropRejectReason;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::i18n::{tr, tr_args};

/// Encodes starting a drag-and-drop move for `path_id`.
pub(crate) const fn encode_drag_begin(path_id: u64) -> u64 {
    1 | (path_id << 8)
}

/// Encodes hovering a candidate drop directory during an active Explorer drag.
pub(crate) const fn encode_drag_hover(path_id: u64) -> u64 {
    2 | (path_id << 8)
}

/// Encodes dropping active dragged entries onto an explicit target directory `path_id`.
#[cfg(test)]
pub(crate) const fn encode_drag_drop(path_id: u64) -> u64 {
    3 | (path_id << 8)
}

/// Encodes releasing the captured pointer row: commits onto hovered dir or cancels cleanly.
pub(crate) const fn encode_drag_release() -> u64 {
    4
}

/// Encodes leaving a candidate drop directory `path_id` so stale highlights are cleared.
pub(crate) const fn encode_drag_hover_clear(path_id: u64) -> u64 {
    5 | (path_id << 8)
}

/// Encodes toggling the inline Explorer file filter bar.
#[cfg(test)]
pub(crate) const fn encode_filter_toggle() -> u64 {
    10
}

/// Encodes focusing the inline Explorer file filter input box.
pub(crate) const fn encode_filter_focus() -> u64 {
    11
}

/// Encodes clearing the inline Explorer file filter query (or closing when already empty).
pub(crate) const fn encode_filter_clear() -> u64 {
    12
}

/// Encodes dismissing the inline Explorer file filter bar.
#[cfg(test)]
pub(crate) const fn encode_filter_close() -> u64 {
    13
}

/// Encodes toggling drag Copy mode (`Ctrl`/`Alt` held) mid-drag.
#[cfg(test)]
pub(crate) const fn encode_drag_copy_mode(enabled: bool) -> u64 {
    16 | ((enabled as u64) << 8)
}

/// Encodes `Ctrl+Click` multi-select toggle on `path_id`.
#[cfg(test)]
pub(crate) const fn encode_row_click_ctrl(path_id: u64) -> u64 {
    17 | (path_id << 8)
}

/// Encodes `Shift+Click` range selection to `path_id`.
#[cfg(test)]
pub(crate) const fn encode_row_click_shift(path_id: u64) -> u64 {
    18 | (path_id << 8)
}

/// Encodes selecting an Explorer row without reusing a directory toggle action.
pub(crate) const fn encode_row_click(path_id: u64, directory: bool) -> u64 {
    (if directory { 14 } else { 15 }) | (path_id << 8)
}

/// Updates pointer coordinates for a pending or active Explorer drag (4px arming threshold).
pub(crate) fn update_drag_pointer(
    state: &mut WorkbenchState,
    x: f32,
    y: f32,
    copy_mode: bool,
) -> bool {
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return false;
    };
    let armed = c.explorer_ops_mut().drag_mut().update_pointer(x, y, copy_mode);
    crate::workbench_app::emit::project::explorer::set_drag_copy_mirror(
        armed && c.explorer_ops().drag().is_copy_mode(),
    );
    armed
}

/// Advances the 600ms auto-expand dwell timer and edge auto-scroll bands while dragging.
pub(crate) fn poll_drag_tick(
    state: &mut WorkbenchState,
    now: std::time::Instant,
    pointer_y: f32,
    tree_top_y: f32,
    tree_bottom_y: f32,
) -> Option<std::time::Duration> {
    let (auto_expand, scroll_delta, next_wake) = {
        let Ok(mut c) = state.controller.try_borrow_mut() else {
            return None;
        };
        let tick = c
            .explorer_ops_mut()
            .drag_mut()
            .poll_drag_tick(now, pointer_y, tree_top_y, tree_bottom_y);
        (tick.auto_expand_dir, tick.scroll_delta_rows, tick.next_wake)
    };
    if let Some(dir) = auto_expand {
        let _ = super::reduce::with_controller(state, |c| { c.expand_directory(&dir)?; Ok(()) });
    }
    if scroll_delta < 0 {
        state.shell.w6.scroll.explorer = state.shell.w6.scroll.explorer.saturating_sub(scroll_delta.unsigned_abs() as usize);
    } else if scroll_delta > 0 {
        state.shell.w6.scroll.explorer = state.shell.w6.scroll.explorer.saturating_add(scroll_delta as usize);
    }
    next_wake
}

/// Dispatches Explorer pointer drag begin, hover, leave, release, drop, cancel, and filter payloads.
pub(super) fn reduce_explorer_drag(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let (tag, path_id) = (raw & 0xFF, raw >> 8);
    if matches!(tag, 10..=13) {
        reduce_explorer_filter_action(state, tag);
        return Ok(());
    }
    if let Some(handled) = dispatch_click_or_mode(state, tag, path_id)? {
        return Ok(handled);
    }
    if tag == 0 {
        state.shell.w6.explorer_drag_hover = None;
        crate::workbench_app::emit::project::explorer::set_drag_active_mirror(false);
        crate::workbench_app::emit::project::explorer::set_drag_copy_mirror(false);
        return super::reduce::with_controller(state, |c| {
            c.explorer_ops_mut().cancel_drag();
            Ok(())
        });
    }
    let path = resolve_drag_path(state, tag, path_id);
    if tag != 4 && path.is_none() {
        return Ok(());
    }
    let origin = state.shell.w6.last_pointer_pos.map(|p| (p.x.0, p.y.0));
    let (next_hover, rejected) = apply_drag_tag(state, tag, path, origin)?;
    if tag == 1 {
        crate::workbench_app::emit::project::explorer::set_drag_active_mirror(true);
    } else if matches!(tag, 3 | 4) {
        crate::workbench_app::emit::project::explorer::set_drag_active_mirror(false);
        crate::workbench_app::emit::project::explorer::set_drag_copy_mirror(false);
    }
    state.shell.w6.explorer_drag_hover = next_hover;
    if let Some(detail) = rejected {
        state.shell.notice = Some(tr_args(
            "explorer-drag-rejected",
            &[("reason", ArgValue::Str(&detail))],
        ));
    }
    Ok(())
}

/// Dispatches row click (`Single`/`Ctrl`/`Shift`) and mid-drag copy-mode toggle tags.
fn dispatch_click_or_mode(
    state: &mut WorkbenchState,
    tag: u64,
    path_id: u64,
) -> Result<Option<()>, String> {
    use super::explorer_click::{ExplorerClickMode, select_row, select_row_with_mode};
    match tag {
        14 | 15 => select_row(state, path_id, tag == 14).map(Some),
        16 => {
            crate::workbench_app::emit::project::explorer::set_drag_copy_mirror(path_id != 0);
            super::reduce::with_controller(state, |c| {
                c.explorer_ops_mut().drag_mut().set_copy_mode(path_id != 0);
                Ok(())
            })
            .map(Some)
        }
        17 => select_row_with_mode(state, path_id, ExplorerClickMode::Toggle).map(Some),
        18 => select_row_with_mode(state, path_id, ExplorerClickMode::Range).map(Some),
        _ => Ok(None),
    }
}

/// Resolves `path_id` from the interner for drag tags carrying a target path.
fn resolve_drag_path(state: &WorkbenchState, tag: u64, path_id: u64) -> Option<String> {
    if tag == 4 {
        return None;
    }
    state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
}

/// Applies one drag lifecycle tag inside a scoped controller borrow.
fn apply_drag_tag(
    state: &mut WorkbenchState,
    tag: u64,
    path: Option<String>,
    pointer_origin: Option<(f32, f32)>,
) -> Result<(Option<String>, Option<String>), String> {
    let mut c = super::reduce::controller_mut(state)?;
    match tag {
        1 => {
            if let Some(src) = path {
                let ws_gen = c.workspace_gen();
                let selected = c.explorer_selected_paths();
                let sources = if selected.len() > 1 && selected.iter().any(|p| p == &src) {
                    c.explorer_selection_roots()
                } else {
                    vec![src]
                };
                if let Some(origin) = pointer_origin {
                    let _ = c.explorer_ops_mut().begin_drag_pending(sources, origin, false, ws_gen);
                } else {
                    let _ = c.explorer_ops_mut().begin_drag(sources, ws_gen);
                }
            }
            Ok((None, None))
        }
        2 => {
            if let Some(dir) = path {
                let collapsed = c.explorer_is_collapsed_dir(&dir);
                c.explorer_ops_mut().drag_mut().update_hover_timed(Some(dir), collapsed, std::time::Instant::now());
            }
            Ok((c.explorer_ops().drag_hover_dir().map(str::to_owned), None))
        }
        3 => path.map_or(Ok((None, None)), |target| commit_or_cancel_self(&mut c, &target)),
        4 => {
            if !c.explorer_ops().drag().is_armed() {
                c.explorer_ops_mut().cancel_drag();
                return Ok((None, None));
            }
            match c.explorer_ops().drag_hover_dir().map(str::to_owned) {
                Some(target) => commit_or_cancel_self(&mut c, &target),
                None => { c.explorer_ops_mut().cancel_drag(); Ok((None, None)) }
            }
        }
        5 => {
            if let Some(dir) = path && c.explorer_ops().drag_hover_dir() == Some(dir.as_str()) {
                c.explorer_ops_mut().hover_drop_target(None);
            }
            Ok((c.explorer_ops().drag_hover_dir().map(str::to_owned), None))
        }
        _ => Ok((None, None)),
    }
}

/// Cancels silently when moving onto the single dragged source; copies when copy mode is active.
fn commit_or_cancel_self(
    c: &mut KodeWorkbench,
    target_dir: &str,
) -> Result<(Option<String>, Option<String>), String> {
    let copy_mode = c.explorer_ops().drag().is_copy_mode();
    if !copy_mode && c.explorer_ops().drag_sources() == [target_dir] {
        c.explorer_ops_mut().cancel_drag();
        return Ok((None, None));
    }
    let ws_gen = c.workspace_gen();
    let ops = FileOpLifecycle::new(PathBuf::from(c.workspace_root_str()));
    match c.explorer_ops_mut().commit_drop(&ops, target_dir, ws_gen) {
        Ok(outcome) => {
            if !outcome.rewrites.is_empty() {
                c.note_explorer_renames(&outcome.rewrites);
                c.apply_path_rewrites(&outcome.rewrites);
            }
            c.invalidate_quick_open_index();
            c.refresh_workspace()?;
            if let Some(first_copy) = outcome.copied.first() {
                c.select_explorer_path(first_copy.clone());
            }
            Ok((None, None))
        }
        Err(DropRejectReason::SameParentNoOp { .. } | DropRejectReason::NoActiveDrag) => {
            Ok((None, None))
        }
        Err(reason) => Ok((None, Some(format_drop_reject_reason(&reason)))),
    }
}

/// Handles inline Explorer filter toggle/focus/clear/close actions without extra route slots.
fn reduce_explorer_filter_action(state: &mut WorkbenchState, tag: u64) {
    let w6 = &mut state.shell.w6;
    match tag {
        10 => {
            if w6.explorer_filter_open {
                w6.close_explorer_filter();
            } else {
                w6.explorer_filter_open = true;
                w6.explorer_filter_focused = true;
            }
        }
        11 => {
            w6.explorer_filter_open = true;
            w6.explorer_filter_focused = true;
        }
        12 => {
            if w6.explorer_filter_query.is_empty() {
                w6.close_explorer_filter();
            } else {
                w6.explorer_filter_query.clear();
                w6.explorer_filter_focused = true;
            }
        }
        13 => w6.close_explorer_filter(),
        _ => {}
    }
}

/// Formats drag-and-drop rejection errors into localized user-facing copy (never raw `Debug`).
fn format_drop_reject_reason(reason: &DropRejectReason) -> String {
    match reason {
        DropRejectReason::CycleIntoSelfOrDescendant { .. } => tr("explorer-drag-cycle"),
        DropRejectReason::Collision { destination } => {
            tr_args("explorer-drag-collision", &[("dest", ArgValue::Str(destination))])
        }
        DropRejectReason::StaleWorkspaceGeneration { .. } => tr("explorer-drag-stale"),
        DropRejectReason::RootProtected => tr("explorer-drag-root-protected"),
        DropRejectReason::InvalidDestination(_) => tr("explorer-drag-invalid-dest"),
        DropRejectReason::SameParentNoOp { .. } | DropRejectReason::NoActiveDrag => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use kpui::prelude::WindowId;

    use crate::workbench_app::input::dismiss_overlays;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "kode-drag-msg-{tag}-{}-{nanos}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            let _ = fs::create_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_state(root: &std::path::Path) -> WorkbenchState {
        let controller = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("{e}"));
        let win_gen = std::num::NonZeroU32::new(1).unwrap_or_else(|| panic!("nonzero"));
        WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::new(1, win_gen))
    }

    #[test]
    fn reducer_handles_drag_move_hover_reject_and_escape_cancel() {
        let tmp = Scratch::new("lifecycle");
        let _ = fs::create_dir_all(tmp.0.join("src/nested"));
        let _ = fs::create_dir_all(tmp.0.join("dst"));
        let _ = fs::write(tmp.0.join("src/item.rs"), "fn f() {}\n");

        let mut state = make_state(&tmp.0);
        let src_id = state.paths.borrow_mut().intern("src/item.rs");
        let dir_src_id = state.paths.borrow_mut().intern("src");
        let nested_id = state.paths.borrow_mut().intern("src/nested");
        let dst_id = state.paths.borrow_mut().intern("dst");

        // Reject dropping a directory into its own descendant via captured release.
        reduce_explorer_drag(&mut state, encode_drag_begin(dir_src_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_hover(nested_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.shell.w6.explorer_drag_hover.as_deref(), Some("src/nested"));
        reduce_explorer_drag(&mut state, encode_drag_release())
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(state.shell.w6.explorer_drag_hover.is_none());
        assert!(state.shell.notice.is_some());

        // Hovering away before releasing cancels cleanly without moving.
        reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_hover_clear(dst_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(state.shell.w6.explorer_drag_hover.is_none());
        reduce_explorer_drag(&mut state, encode_drag_release())
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!state.controller.borrow().explorer_ops().drag_is_active());
        assert!(tmp.0.join("src/item.rs").exists());

        // Escape cancels an active drag even before any hover occurs.
        reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(state.controller.borrow().explorer_ops().drag_is_active());
        assert!(dismiss_overlays(&mut state));
        assert!(!state.controller.borrow().explorer_ops().drag_is_active());

        // Valid captured drag-and-drop moves the file onto the hovered directory.
        reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.shell.w6.explorer_drag_hover.as_deref(), Some("dst"));
        reduce_explorer_drag(&mut state, encode_drag_release())
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(state.shell.w6.explorer_drag_hover.is_none());
        assert!(tmp.0.join("dst/item.rs").exists());
        assert!(!tmp.0.join("src/item.rs").exists());
    }

    #[test]
    fn normal_folder_click_cancels_silently_without_notice() {
        let tmp = Scratch::new("folder-click");
        let _ = fs::create_dir_all(tmp.0.join("crates"));
        let mut state = make_state(&tmp.0);
        let dir_id = state.paths.borrow_mut().intern("crates");

        // Self-drop via explicit tag 3 cancels silently.
        reduce_explorer_drag(&mut state, encode_drag_begin(dir_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_drop(dir_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!state.controller.borrow().explorer_ops().drag_is_active());
        assert!(state.shell.notice.is_none());
        assert!(tmp.0.join("crates").is_dir());

        // Normal folder click via captured release cancels silently.
        reduce_explorer_drag(&mut state, encode_drag_begin(dir_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_release())
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!state.controller.borrow().explorer_ops().drag_is_active());
        assert!(state.shell.w6.explorer_drag_hover.is_none());
        assert!(state.shell.notice.is_none());
        assert!(tmp.0.join("crates").is_dir());
    }

    #[test]
    fn normal_file_click_does_not_leave_sticky_drag() {
        let tmp = Scratch::new("file-click");
        let _ = fs::create_dir_all(tmp.0.join("dst"));
        let _ = fs::write(tmp.0.join("Cargo.toml"), "[package]\n");
        let mut state = make_state(&tmp.0);
        let file_id = state.paths.borrow_mut().intern("Cargo.toml");
        let dst_id = state.paths.borrow_mut().intern("dst");

        reduce_explorer_drag(&mut state, encode_drag_begin(file_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_release())
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(!state.controller.borrow().explorer_ops().drag_is_active());

        // Subsequent hover over a folder must not arm a drop highlight or move.
        reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(state.shell.w6.explorer_drag_hover.is_none());
        assert!(state.shell.notice.is_none());
        assert!(tmp.0.join("Cargo.toml").exists());
        assert!(!tmp.0.join("dst/Cargo.toml").exists());
    }
}
