// @author kongweiguang
#![deny(unsafe_code)]

//! Route payload codecs and reducer dispatch for Explorer drag-and-drop moves.

use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_core::workspace::FileOpLifecycle;

use super::WorkbenchState;
use crate::explorer::ops::DropRejectReason;
use crate::workbench_app::i18n::tr_args;

/// Encodes starting a drag-and-drop move for `path_id`.
pub(crate) const fn encode_drag_begin(path_id: u64) -> u64 {
    1 | (path_id << 8)
}

/// Encodes hovering a candidate drop directory during an active Explorer drag.
pub(crate) const fn encode_drag_hover(path_id: u64) -> u64 {
    2 | (path_id << 8)
}

/// Encodes dropping active dragged entries onto `path_id`.
pub(crate) const fn encode_drag_drop(path_id: u64) -> u64 {
    3 | (path_id << 8)
}

/// Dispatches Explorer pointer drag begin, hover, drop, or cancel payloads.
pub(super) fn reduce_explorer_drag(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let (tag, path_id) = (raw & 0xFF, raw >> 8);
    if tag == 0 {
        state.shell.w6.explorer_drag_hover = None;
        return super::reduce::with_controller(state, |c| {
            c.explorer_ops_mut().cancel_drag();
            Ok(())
        });
    }
    let Some(path) = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|p| p.get(path_id).map(str::to_owned))
    else {
        return Ok(());
    };

    // Scope controller borrow so shell hover/notice updates never alias RefMut.
    let (next_hover, rejected) = {
        let mut c = super::reduce::controller_mut(state)?;
        let ws_gen = c.workspace_gen();
        match tag {
            1 => {
                let _ = c.explorer_ops_mut().begin_drag(vec![path], ws_gen);
                (None, None)
            }
            2 => {
                c.explorer_ops_mut().hover_drop_target(Some(path));
                (
                    c.explorer_ops().drag_hover_dir().map(str::to_owned),
                    None,
                )
            }
            3 => {
                let ops = FileOpLifecycle::new(PathBuf::from(c.workspace_root_str()));
                match c.explorer_ops_mut().commit_drop(&ops, &path, ws_gen) {
                    Ok(outcome) => {
                        c.apply_path_rewrites(&outcome.rewrites);
                        c.invalidate_quick_open_index();
                        c.refresh_workspace()?;
                        (None, None)
                    }
                    Err(DropRejectReason::SameParentNoOp { .. } | DropRejectReason::NoActiveDrag) => {
                        (None, None)
                    }
                    Err(reason) => (None, Some(format!("{reason:?}"))),
                }
            }
            _ => return Ok(()),
        }
    };

    state.shell.w6.explorer_drag_hover = next_hover;
    if let Some(detail) = rejected {
        state.shell.notice = Some(tr_args(
            "explorer-drag-rejected",
            &[("reason", ArgValue::Str(&detail))],
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use kpui::prelude::WindowId;

    use crate::workbench_app::controller::KodeWorkbench;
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

        // Reject dropping a directory into its own descendant.
        reduce_explorer_drag(&mut state, encode_drag_begin(dir_src_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_hover(nested_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.shell.w6.explorer_drag_hover.as_deref(), Some("src/nested"));
        reduce_explorer_drag(&mut state, encode_drag_drop(nested_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(state.shell.w6.explorer_drag_hover.is_none());
        assert!(state.shell.notice.is_some());

        // Escape cancels an active drag even before any hover occurs.
        reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(state.controller.borrow().explorer_ops().drag_is_active());
        assert!(dismiss_overlays(&mut state));
        assert!(!state.controller.borrow().explorer_ops().drag_is_active());

        // Valid drag-and-drop moves the file on disk and clears hover state.
        reduce_explorer_drag(&mut state, encode_drag_begin(src_id))
            .unwrap_or_else(|e| panic!("{e}"));
        reduce_explorer_drag(&mut state, encode_drag_hover(dst_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(state.shell.w6.explorer_drag_hover.as_deref(), Some("dst"));
        reduce_explorer_drag(&mut state, encode_drag_drop(dst_id))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(state.shell.w6.explorer_drag_hover.is_none());
        assert!(tmp.0.join("dst/item.rs").exists());
        assert!(!tmp.0.join("src/item.rs").exists());
    }
}
