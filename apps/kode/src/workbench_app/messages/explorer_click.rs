// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer row activation is separate from disclosure and editor tab activation.

use std::time::{Duration, Instant};

use super::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

/// Tracks a pair of clicks by row identity, independent of which child element was hit.
#[derive(Clone, Debug, Default)]
pub(crate) struct ExplorerClickTracker {
    last: Option<(u64, Instant)>,
}

impl ExplorerClickTracker {
    /// Consumes a completed pair so a third click starts a fresh sequence.
    pub(crate) fn register(&mut self, path_id: u64, now: Instant) -> bool {
        let double = self.last.is_some_and(|(previous, at)| {
            previous == path_id
                && now
                    .checked_duration_since(at)
                    .is_some_and(|gap| gap <= Duration::from_millis(400))
        });
        self.last = if double { None } else { Some((path_id, now)) };
        double
    }

    /// Prevents disclosure, file, or unrelated actions from continuing a row click sequence.
    pub(crate) fn reset(&mut self) {
        self.last = None;
    }
}

/// Clears Explorer keyboard ownership when a command explicitly focuses an editor surface.
pub(super) fn blur_for_message(state: &mut WorkbenchState, message: &super::WorkbenchMsg) {
    if matches!(
        message,
        super::WorkbenchMsg::OpenFile(_)
            | super::WorkbenchMsg::OpenLocation(_)
            | super::WorkbenchMsg::ActivateTab(_)
            | super::WorkbenchMsg::NewTab
            | super::WorkbenchMsg::SplitEditor
            | super::WorkbenchMsg::SplitRight
            | super::WorkbenchMsg::SplitDown
            | super::WorkbenchMsg::CloseSplit
            | super::WorkbenchMsg::MoveTabToOtherPane
            | super::WorkbenchMsg::FocusNextPane
            | super::WorkbenchMsg::FocusPrevPane
            | super::WorkbenchMsg::ReturnToEditor
            | super::WorkbenchMsg::FocusEditor
            | super::WorkbenchMsg::FocusSplitGroup(_)
            | super::WorkbenchMsg::QuickOpenAcceptRow(_)
    ) {
        state.shell.w6.explorer_tree_focused = false;
        state.shell.w6.explorer_click.reset();
    }
}

/// Applies an immediate disclosure action while assigning keyboard focus to the tree.
pub(super) fn toggle_directory(state: &mut WorkbenchState, id: u64) -> Result<(), String> {
    state.shell.w6.explorer_click.reset();
    state.shell.w6.explorer_tree_focused = true;
    state.shell.w6.explorer_filter_focused = false;
    super::reduce_tools::toggle_directory(state, id)
}

/// Reveals the active file explicitly, clearing a filter that could otherwise hide it.
pub(super) fn locate_active_file(state: &mut WorkbenchState) -> Result<(), String> {
    state.shell.close_popup();
    state.shell.w6.close_explorer_filter();
    super::reduce::with_controller(
        state,
        crate::workbench_app::controller::KodeWorkbench::locate_active_file,
    )?;
    state.shell.w6.pending_explorer_reveal = true;
    let _ = crate::workbench_app::input::reconcile_explorer_reveal(state);
    Ok(())
}

/// Modifier semantics for Explorer row clicks (`Click`, `Ctrl+Click`, `Shift+Click`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplorerClickMode {
    Single { directory: bool },
    Toggle,
    Range,
}

/// Selects a row; single-click toggles folders and opens files while keeping tree focus.
///
/// Delegates to `select_row_with_mode` using plain single-click semantics.
pub(super) fn select_row(
    state: &mut WorkbenchState,
    id: u64,
    directory: bool,
) -> Result<(), String> {
    select_row_with_mode(state, id, ExplorerClickMode::Single { directory })
}

/// Applies Explorer row selection with `Ctrl+Click` toggle and `Shift+Click` range semantics.
pub(crate) fn select_row_with_mode(
    state: &mut WorkbenchState,
    id: u64,
    mode: ExplorerClickMode,
) -> Result<(), String> {
    let path = state
        .paths
        .try_borrow()
        .ok()
        .and_then(|paths| paths.get(id).map(str::to_owned))
        .ok_or_else(|| "the requested path is no longer available".to_string())?;
    state.shell.close_popup();
    state.shell.w6.explorer_filter_focused = false;
    state.shell.w6.explorer_tree_focused = true;
    state.shell.active_input = ActiveInput::Editor;
    match mode {
        ExplorerClickMode::Toggle => {
            state.shell.w6.explorer_click.reset();
            super::reduce::with_controller(state, |controller| {
                controller.explorer_mut_toggle_select(&path);
                Ok(())
            })
        }
        ExplorerClickMode::Range => {
            state.shell.w6.explorer_click.reset();
            let filter = state.shell.w6.active_explorer_filter().to_owned();
            super::reduce::with_controller(state, |controller| {
                let rows = controller.explorer_projected_rows(&filter);
                controller.explorer_mut_select_range(&rows, &path);
                Ok(())
            })
        }
        ExplorerClickMode::Single { directory } => {
            let double = state.shell.w6.explorer_click.register(id, Instant::now());
            super::reduce::with_controller(state, |controller| {
                controller.select_explorer_path(path);
                Ok(())
            })?;
            if directory {
                if !double {
                    super::reduce_tools::toggle_directory(state, id)?;
                }
            } else {
                super::reduce_tools::open_file(state, id)?;
                super::git_log_lsp::sync_lsp_active_doc(state);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_click_requires_the_same_row_and_a_recent_first_click() {
        let mut clicks = ExplorerClickTracker::default();
        let start = Instant::now();
        assert!(!clicks.register(1, start));
        assert!(!clicks.register(2, start + Duration::from_millis(100)));
        assert!(clicks.register(2, start + Duration::from_millis(200)));
        assert!(!clicks.register(2, start + Duration::from_millis(250)));
        assert!(!clicks.register(2, start + Duration::from_millis(800)));
        clicks.reset();
        assert!(!clicks.register(2, start + Duration::from_millis(850)));
    }
}
