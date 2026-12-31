// @author kongweiguang
#![deny(unsafe_code)]

//! Executes the few menu actions that need more than a direct existing workbench route.

use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::messages::{WindowAction, reduce};
use crate::workbench_app::shell_state::{ActiveInput, MenuBarAction, PopupKind};

/// Closes the expanded menu bar unless the incoming message keeps it open.
pub(super) fn sync_for_message(state: &mut WorkbenchState, message: &WorkbenchMsg) {
    // Any pointer-driven command dismisses a lingering icon tooltip immediately.
    if state.w10.tooltip.current_target().is_some() {
        state.w10.tooltip.dismiss();
    }
    if matches!(message, WorkbenchMsg::WindowAction(WindowAction::Maximize)) {
        state.shell.window_maximized = !state.shell.window_maximized;
    }
    let keep = match message {
        WorkbenchMsg::TogglePopup(PopupKind::Menu) => true,
        WorkbenchMsg::TopMenuAction(raw) => {
            MenuBarAction::from_raw(*raw).is_some_and(MenuBarAction::is_menu_state_action)
        }
        _ => false,
    };
    if !keep {
        state.shell.menu_bar.close();
        if state.shell.open_popup == Some(PopupKind::Menu) {
            state.shell.open_popup = None;
        }
    }
}

/// Closes Commit-panel transient dropdowns/menus so they never linger behind competing popups.
pub(crate) fn dismiss_commit_popups(state: &mut WorkbenchState) {
    state.shell.commit_drawers.active_menu =
        crate::workbench_app::emit::project::commit::menus::CommitMenuKind::None;
}

/// Closes transient popup menus that compete with a newly opened popup overlay.
pub(crate) fn dismiss_competing_popups(state: &mut WorkbenchState) {
    dismiss_commit_popups(state);
    state.shell.diff_options_open = false;
    state.shell.git_options_open = false;
    state.shell.menu_bar.close();
    state.shell.overflow_zone = None;
    if state.shell.open_popup.is_some() {
        state.shell.close_popup();
    }
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        let log = controller.git_log_mut();
        log.close_commit_menu();
        log.close_filter_dropdown();
        log.close_branch_menu();
    }
}

/// Toggles a topbar/chrome popup, hydrating the branch inventory on its first open.
pub(crate) fn toggle_popup(state: &mut WorkbenchState, popup: PopupKind) -> Result<(), String> {
    if popup == PopupKind::Menu {
        dismiss_commit_popups(state);
        state.shell.diff_options_open = false;
        state.shell.close_popup();
        state.shell.overflow_zone = None;
        state.shell.menu_bar.toggle();
        if state.shell.menu_bar.expanded {
            state.shell.open_popup = Some(PopupKind::Menu);
        }
        return Ok(());
    }
    let opening_popup = state.shell.open_popup != Some(popup);
    let opening_branch_popup = popup == PopupKind::Branch && opening_popup;
    if opening_popup {
        dismiss_competing_popups(state);
    }
    state.shell.menu_bar.close();
    state.shell.overflow_zone = None;
    state.shell.tab_overflow_page = 0;
    state.shell.open_popup = opening_popup.then_some(popup);
    if popup == PopupKind::Project && opening_popup {
        let _ = reduce::with_controller(state, |controller| {
            crate::workbench_app::emit::overlays::project_switcher::refresh_path_cache(
                controller.explorer_ops().recent().entries(),
                &controller.workspace_root_str(),
            );
            Ok(())
        });
    }
    if opening_branch_popup {
        if !state.shell.focus_overlay_open {
            state.shell.focus_origin = Some(
                crate::workbench_app::input::focus::capture_shell_focus(&state.shell),
            );
            state.shell.focus_overlay_open = true;
        }
        if !matches!(
            state.shell.active_input,
            ActiveInput::BranchFilter | ActiveInput::NewBranch
        ) {
            state.shell.w6.branch_prev_input = Some(state.shell.active_input);
        }
        state.shell.active_input = ActiveInput::BranchFilter;
        state.shell.branch_flow.selected_row = None;
        reduce::with_controller(state, |controller| {
            let _ = controller.sync_active_repo_to_active_editor();
            controller.hydrate_branch_inventory_on_popup_open();
            Ok(())
        })?;
        crate::workbench_app::controller::git_multi_repo::force_sync_git_multi_ui(state);
    } else if !opening_popup && popup == PopupKind::Branch {
        state.shell.close_popup();
    }
    Ok(())
}

/// Applies menu state transitions and delegates edit actions to existing workbench services.
pub(super) fn reduce_menu_bar_action(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let Some(action) = MenuBarAction::from_raw(raw) else {
        state.shell.menu_bar.close();
        return Ok(());
    };
    match action {
        MenuBarAction::SelectTopLevel(index) => state.shell.menu_bar.select(index),
        MenuBarAction::ToggleOverflow => state.shell.menu_bar.toggle_overflow(),
        MenuBarAction::Undo => {
            state.shell.menu_bar.close();
            reduce::with_controller(state, |controller| {
                let _ = controller.undo_active()?;
                Ok(())
            })?;
            crate::workbench_app::input::editor::edit_entry::sync_mc_from_controller(state);
        }
        MenuBarAction::Redo => {
            state.shell.menu_bar.close();
            reduce::with_controller(state, |controller| {
                let _ = controller.redo_active()?;
                Ok(())
            })?;
            crate::workbench_app::input::editor::edit_entry::sync_mc_from_controller(state);
        }
        MenuBarAction::SaveAll => {
            state.shell.menu_bar.close();
            reduce::with_controller(state, |controller| {
                let _ = controller.save_dirty_file_backed_documents()?;
                Ok(())
            })?;
        }
        MenuBarAction::Find => open_find_card(state, false),
        MenuBarAction::Replace => open_find_card(state, true),
        MenuBarAction::FormatDocument => {
            state.shell.menu_bar.close();
            let _ = crate::workbench_app::messages::reduce_tools::format_save::format_selection_or_document(state);
        }
        MenuBarAction::GoToDefinition => {
            state.shell.menu_bar.close();
            let _ = crate::workbench_app::input::diff_lsp_events::handle_go_to_definition(state);
        }
        MenuBarAction::About => {
            state.shell.menu_bar.close();
            state.shell.notice = Some(crate::workbench_app::i18n::tr("menubar-help-about"));
        }
    }
    Ok(())
}

/// Opens the inline editor Find card and focuses its query or replacement field.
fn open_find_card(state: &mut WorkbenchState, replace: bool) {
    state.shell.menu_bar.close();
    let mut find = std::mem::take(&mut state.shell.w6.find_replace);
    if replace {
        find.open_replace();
    } else {
        find.open_find();
    }
    find.sync_to_w6(state);
    state.shell.w6.find_replace = find;
    state.shell.active_input = ActiveInput::EditorFind;
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::toggle_popup;
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::shell_state::PopupKind;

    static NEXT_REPO_ID: AtomicU64 = AtomicU64::new(1);

    struct TempRepo(PathBuf);

    impl TempRepo {
        /// Creates an unborn repository so the workbench starts with an empty branch inventory.
        fn unborn() -> Self {
            let id = NEXT_REPO_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("kode-branch-popup-{}-{id}", std::process::id()));
            std::fs::create_dir_all(&path)
                .unwrap_or_else(|error| panic!("create temp repo: {error}"));
            let repo = Self(path);
            repo.git(&["init", "--quiet"]);
            repo.git(&["config", "user.name", "Kode Popup Test"]);
            repo.git(&["config", "user.email", "popup-test@example.invalid"]);
            repo
        }

        /// Writes and commits one file so Git creates the repository's first local branch.
        fn commit(&self) {
            std::fs::write(self.0.join("first.txt"), b"first branch\n")
                .unwrap_or_else(|error| panic!("write temp file: {error}"));
            self.git(&["add", "first.txt"]);
            self.git(&["commit", "--quiet", "-m", "initial branch"]);
        }

        /// Runs one Git command in the disposable repository and returns standard output.
        fn git(&self, args: &[&str]) -> String {
            run_git(&self.0, args)
        }
    }

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Runs a Git command and reports its stderr when the process fails.
    fn run_git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// Loads a newly created local branch into the picker on the first popup open.
    #[test]
    fn branch_popup_refreshes_local_branches_when_opened() {
        let repo = TempRepo::unborn();
        let controller =
            KodeWorkbench::new(&repo.0).unwrap_or_else(|error| panic!("open workbench: {error}"));
        repo.commit();
        let branch = repo.git(&["branch", "--show-current"]);
        let mut state = WorkbenchState::new(
            Rc::new(RefCell::new(controller)),
            kpui::types::WindowId::INVALID,
        );

        toggle_popup(&mut state, PopupKind::Branch)
            .unwrap_or_else(|error| panic!("open branch popup: {error}"));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let _ = state.controller.borrow_mut().poll_async_services();
            if state
                .controller
                .borrow()
                .local_branch_names_for_test()
                .iter()
                .any(|name| name == &branch)
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
        assert!(
            state
                .controller
                .borrow()
                .local_branch_names_for_test()
                .iter()
                .any(|name| name == &branch)
        );
    }

    #[test]
    fn opening_branch_diff_or_commit_menu_dismisses_commit_active_menu() {
        use crate::workbench_app::emit::project::commit::menus::CommitMenuKind;
        use crate::workbench_app::messages::G3Command;

        let repo = TempRepo::unborn();
        repo.commit();
        let controller =
            KodeWorkbench::new(&repo.0).unwrap_or_else(|error| panic!("open workbench: {error}"));
        let mut state = WorkbenchState::new(
            Rc::new(RefCell::new(controller)),
            kpui::types::WindowId::INVALID,
        );

        // 1. Opening Branch Popup clears Commit More menu.
        state.shell.commit_drawers.active_menu = CommitMenuKind::More;
        toggle_popup(&mut state, PopupKind::Branch)
            .unwrap_or_else(|e| panic!("open branch popup: {e}"));
        assert_eq!(state.shell.open_popup, Some(PopupKind::Branch));
        assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::None);

        // 2. Opening Diff Options clears Commit More menu and Branch Popup.
        state.shell.commit_drawers.active_menu = CommitMenuKind::More;
        super::super::g3::reduce_g3(
            &mut state,
            crate::workbench_app::messages::WorkbenchMsg::G3(G3Command::DiffToggleOptions),
        )
        .unwrap_or_else(|e| panic!("toggle diff options: {e}"));
        assert!(state.shell.diff_options_open);
        assert_eq!(state.shell.open_popup, None);
        assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::None);

        // 3. Opening Git Log Commit Menu clears Commit More menu and Diff Options.
        state.shell.commit_drawers.active_menu = CommitMenuKind::More;
        super::dismiss_competing_popups(&mut state);
        assert!(!state.shell.diff_options_open);
        assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::None);

        // 4. Escape clears Commit active menu when no higher modal is open.
        state.shell.commit_drawers.active_menu = CommitMenuKind::More;
        assert!(crate::workbench_app::input::routing::handle_platform_input(
            &mut state,
            &kpui::platform::PlatformEvent::KeyInput {
                window: kpui::types::WindowId::INVALID,
                virtual_key: 0x1B,
                pressed: true,
                modifiers: 0,
            },
        ));
        assert_eq!(state.shell.commit_drawers.active_menu, CommitMenuKind::None);
    }
}
