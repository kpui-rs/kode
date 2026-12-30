// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer row activation is separate from disclosure and editor tab activation.

use std::time::{Duration, Instant};

use super::WorkbenchState;
use crate::workbench_app::input::focus::FocusOrigin;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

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

/// Auto-reveals the active editor file in Explorer when `explorer.autoReveal` is enabled.
///
/// Leaves keyboard focus and active filters untouched so switching tabs never interrupts editing.
pub(crate) fn auto_reveal_active_file(state: &mut WorkbenchState) {
    if !state.shell.settings.explorer_auto_reveal {
        return;
    }
    let locate_ok = super::reduce::with_controller(
        state,
        crate::workbench_app::controller::KodeWorkbench::locate_active_file,
    )
    .is_ok();
    if locate_ok {
        state.shell.w6.pending_explorer_reveal = true;
        let _ = crate::workbench_app::input::reconcile_explorer_reveal(state);
    }
}

/// Modifier semantics for Explorer row clicks (`Click`, `Ctrl+Click`, `Shift+Click`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplorerClickMode {
    Single { directory: bool },
    Toggle,
    Range,
}

/// Assigns keyboard focus to the Project Explorer tree, including updating any saved overlay origin.
fn focus_explorer_tree(state: &mut WorkbenchState) {
    state.shell.active_input = ActiveInput::Editor;
    state.shell.w6.explorer_filter_focused = false;
    state.shell.w6.explorer_tree_focused = true;
    state.shell.panel_focus = Some(PanelId::Project);
    if state.shell.focus_overlay_open {
        state.shell.focus_origin = Some(FocusOrigin::ExplorerTree);
    }
}

/// Applies Explorer row selection with `Ctrl+Click` toggle and `Shift+Click` range semantics.
///
/// Single-clicking a file previews/opens it while preserving Explorer keyboard focus so `F2`,
/// `Delete`, and arrow navigation continue working on the selected row. Double-clicking a file
/// transfers keyboard focus to the Editor.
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
    focus_explorer_tree(state);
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
                if double {
                    state.shell.focus_editor();
                    if state.shell.focus_overlay_open {
                        state.shell.focus_origin = Some(FocusOrigin::Editor);
                    }
                } else {
                    focus_explorer_tree(state);
                }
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

    fn send_key(state: &mut WorkbenchState, vk: u32, modifiers: u16) {
        use kpui::platform::PlatformEvent;
        use kpui::prelude::WindowId;
        assert!(crate::workbench_app::input::routing::handle_platform_input(
            state,
            &PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: vk,
                pressed: true,
                modifiers,
            },
        ));
    }

    fn settle_explorer(state: &mut WorkbenchState) {
        let mut c = state.controller.borrow_mut();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            c.poll_explorer();
            if !c.explorer_has_pending() {
                return;
            }
            std::thread::yield_now();
        }
    }

    fn new_focus_fixture(tag: &str) -> (std::path::PathBuf, kpui::prelude::ValueState<WorkbenchState>, u64, u64) {
        use std::cell::RefCell;
        use std::fs;
        use std::rc::Rc;
        use std::time::{SystemTime, UNIX_EPOCH};
        use kpui::prelude::{ValueState, WindowId};
        use crate::workbench_app::controller::KodeWorkbench;

        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("kode-w96-{tag}-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        fs::write(root.join("alpha.rs"), "pub fn alpha() {}\n").unwrap_or_else(|e| panic!("w1: {e}"));
        fs::write(root.join("beta.rs"), "pub fn beta() {}\n").unwrap_or_else(|e| panic!("w2: {e}"));
        let controller = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
        let mut state = ValueState(WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID));
        state.0.shell.activate_panel(PanelId::Project);
        state.0.shell.focus_overlay_open = true;
        state.0.shell.focus_origin = Some(FocusOrigin::Editor);
        let alpha_id = state.0.paths.borrow_mut().intern("alpha.rs");
        let beta_id = state.0.paths.borrow_mut().intern("beta.rs");
        (root, state, alpha_id, beta_id)
    }

    #[test]
    fn single_click_keeps_explorer_focus_for_f2_rename_and_double_click_or_enter_focuses_editor() {
        use kpui::platform::PlatformEvent;
        use kpui::prelude::{Tx, WindowId};
        use crate::workbench_app::input::routing::{InputTarget, handle_platform_input, resolve_input_target};
        use crate::workbench_app::messages::{WorkbenchMsg, reduce_workbench};

        let (root, mut state, alpha_id, beta_id) = new_focus_fixture("explorer-focus");
        let click = crate::workbench_app::messages::explorer_drag::encode_row_click;
        let dispatch = |st: &mut _, id| {
            reduce_workbench(st, WorkbenchMsg::ExplorerDrag(click(id, false)), &mut Tx::new())
                .unwrap_or_else(|e| panic!("click: {e:?}"));
        };

        // Single-click previews/opens alpha.rs while keeping Explorer focus.
        dispatch(&mut state, alpha_id);
        assert!(state.0.shell.w6.explorer_tree_focused);
        assert_eq!(state.0.shell.panel_focus, Some(PanelId::Project));
        assert_eq!(resolve_input_target(&state.0), InputTarget::Panel(PanelId::Project));
        assert_eq!(state.0.controller.borrow().active_relative_path(), "alpha.rs");
        let tabs_before_rename = state.0.controller.borrow().live_tab_view_ids().len();

        // F2 immediately starts inline rename; Ctrl+A + typing replaces the whole name.
        send_key(&mut state.0, 0x71, 0);
        assert_eq!(state.0.shell.w6.explorer_rename_prompt.as_ref().map(|(p, _)| p.as_str()), Some("alpha.rs"));
        send_key(&mut state.0, 0x41, 2);
        assert!(handle_platform_input(&mut state.0, &PlatformEvent::TextInput {
            window: WindowId::INVALID, text: "renamed.rs".to_owned(), from_ime: false,
        }));
        assert_eq!(state.0.shell.w6.explorer_rename_prompt.as_ref().map(|(_, d)| d.as_str()), Some("renamed.rs"));
        send_key(&mut state.0, 0x0D, 0);
        assert!(root.join("renamed.rs").exists() && !root.join("alpha.rs").exists());
        assert_eq!(state.0.controller.borrow().live_tab_view_ids().len(), tabs_before_rename);
        assert_eq!(state.0.controller.borrow().active_relative_path(), "renamed.rs");

        // Double-clicking beta.rs transfers keyboard focus to Editor.
        dispatch(&mut state, beta_id);
        assert!(state.0.shell.w6.explorer_tree_focused);
        dispatch(&mut state, beta_id);
        assert!(!state.0.shell.w6.explorer_tree_focused);
        assert_eq!(resolve_input_target(&state.0), InputTarget::TextSink(ActiveInput::Editor));

        // Enter on a selected file in Explorer also opens/activates it and transfers focus to Editor.
        settle_explorer(&mut state.0);
        state.0.controller.borrow_mut().select_explorer_path("renamed.rs".to_owned());
        focus_explorer_tree(&mut state.0);
        send_key(&mut state.0, 0x0D, 0);
        assert_eq!(state.0.controller.borrow().active_relative_path(), "renamed.rs");
        assert!(!state.0.shell.w6.explorer_tree_focused);
        assert_eq!(resolve_input_target(&state.0), InputTarget::TextSink(ActiveInput::Editor));
        let _ = std::fs::remove_dir_all(&root);
    }
}
