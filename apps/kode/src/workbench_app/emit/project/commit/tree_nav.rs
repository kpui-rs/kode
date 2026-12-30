// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard navigation and refresh-stable selection state for the Commit changes tree.

use kode_git::ChangeTreeEntry;
use kode_git::StageCheckState;

/// Refresh-stable selection cursor for the Commit changes tree.
///
/// Tracks `(path, stage_state)` so Arrow keys stay anchored to the same file across background
/// Git refreshes while never silently auto-checking newly appearing files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommitTreeNav {
    selected_path: Option<String>,
    selected_state: Option<StageCheckState>,
}

impl CommitTreeNav {
    /// Selects `entry` explicitly (for example on single-click preview or keyboard move).
    pub(crate) fn select_entry(&mut self, entry: &ChangeTreeEntry) {
        self.selected_path = Some(entry.path().to_owned());
        self.selected_state = Some(entry.stage_state());
    }

    /// Selects a repository-relative path directly (used by click handlers).
    pub(crate) fn select_path(&mut self, path: &str) {
        self.selected_path = Some(path.to_owned());
    }

    /// Returns the currently selected repository-relative file path, if still present.
    #[must_use]
    pub(crate) fn selected_path(&self) -> Option<&str> {
        self.selected_path.as_deref()
    }

    /// Reconciles selection against a refreshed entry list without auto-staging new files.
    ///
    /// Keeps an exact `(path, stage_state)` match first; if the same path changed stage state
    /// (for example after Space or an external `git add`), keeps the path and updates its state.
    pub(crate) fn reconcile(&mut self, entries: &[ChangeTreeEntry]) {
        let Some(path) = self.selected_path.as_deref() else {
            return;
        };
        if let Some(exact) = entries
            .iter()
            .find(|e| e.path() == path && Some(e.stage_state()) == self.selected_state)
        {
            self.selected_state = Some(exact.stage_state());
            return;
        }
        if let Some(same_path) = entries.iter().find(|e| e.path() == path) {
            self.selected_state = Some(same_path.stage_state());
            return;
        }
        self.selected_path = None;
        self.selected_state = None;
    }

    /// Moves selection by `delta` rows across `ordered_paths` (Arrow Up / Down).
    ///
    /// Returns the newly selected path, or `None` when the list is empty.
    pub(crate) fn step_rows(
        &mut self,
        entries: &[ChangeTreeEntry],
        delta: isize,
    ) -> Option<String> {
        if entries.is_empty() {
            self.selected_path = None;
            self.selected_state = None;
            return None;
        }
        let current = self
            .selected_path
            .as_deref()
            .and_then(|p| entries.iter().position(|e| e.path() == p));
        let next = match current {
            Some(idx) => {
                let len = entries.len() as isize;
                (idx as isize + delta).clamp(0, len - 1) as usize
            }
            None if delta >= 0 => 0,
            None => entries.len() - 1,
        };
        let target = &entries[next];
        self.select_entry(target);
        Some(target.path().to_owned())
    }
}

/// Keyboard commands supported by the focused Commit changes tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommitTreeKey {
    Up,
    Down,
    ToggleStage,
    OpenDiff,
    OpenFile,
    RequestDiscard,
}

/// Dispatches keyboard navigation and actions against the live Commit changes tree.
///
/// `Up/Down` step through entries, `Space` toggles stage/unstage, `Enter` opens Diff, and
/// `Delete` opens the confirmation banner without immediately overwriting workspace files.
pub(crate) fn handle_commit_tree_key(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    key: CommitTreeKey,
) -> Result<bool, String> {
    let root = super::super::actions_ops::active_repo_root(state)?;
    let live_entries = kode_git::GitCliRepo::open(&root)
        .ok()
        .and_then(|repo| repo.status().ok())
        .map(|snap| kode_git::build_change_entries(snap.entries()));
    // Reconcile only against a successful status read so transient errors never clear selection.
    if let Some(ref loaded) = live_entries {
        state.shell.commit_drawers.tree_nav.reconcile(loaded);
    }
    let entries = live_entries.unwrap_or_default();
    match key {
        CommitTreeKey::Up => {
            let _ = state.shell.commit_drawers.tree_nav.step_rows(&entries, -1);
            Ok(true)
        }
        CommitTreeKey::Down => {
            let _ = state.shell.commit_drawers.tree_nav.step_rows(&entries, 1);
            Ok(true)
        }
        CommitTreeKey::ToggleStage => {
            let Some(path) = state
                .shell
                .commit_drawers
                .tree_nav
                .selected_path()
                .map(str::to_owned)
            else {
                return Ok(false);
            };
            let mut c = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_owned())?;
            if c.stage_state_for(&path) == Some(StageCheckState::FullyStaged) {
                c.unstage_file(&path)?;
            } else {
                c.stage_file_disk(&path)?;
            }
            Ok(true)
        }
        CommitTreeKey::OpenDiff => {
            state.shell.commit_drawers.active_menu = super::super::menus::CommitMenuKind::None;
            let Some(path) = state
                .shell
                .commit_drawers
                .tree_nav
                .selected_path()
                .map(str::to_owned)
            else {
                return Ok(false);
            };
            let entry_state = entries
                .iter()
                .find(|e| e.path() == path)
                .map(ChangeTreeEntry::stage_state);
            let mut c = state
                .controller
                .try_borrow_mut()
                .map_err(|_| "workbench controller is already borrowed".to_owned())?;
            let mode = super::super::actions_ops::preferred_diff_mode_for_entry(
                entry_state.or_else(|| c.stage_state_for(&path)),
            );
            c.git_log_mut().open_diff_path(&path, mode)?;
            c.sync_diff_active();
            Ok(true)
        }
        CommitTreeKey::OpenFile => open_selected_file(state),
        CommitTreeKey::RequestDiscard => {
            let Some(path) = state
                .shell
                .commit_drawers
                .tree_nav
                .selected_path()
                .map(str::to_owned)
            else {
                return Ok(false);
            };
            state.shell.commit_drawers.pending_discard_path = Some(path);
            Ok(true)
        }
    }
}

fn open_selected_file(
    state: &mut crate::workbench_app::messages::WorkbenchState,
) -> Result<bool, String> {
    let Some(path) = state
        .shell
        .commit_drawers
        .tree_nav
        .selected_path()
        .map(str::to_owned)
    else {
        return Ok(false);
    };
    let mut c = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_owned())?;
    let ws_rel = super::super::actions_ops::repo_rel_to_workspace_rel(&c, &path);
    c.open_file(&ws_rel)?;
    Ok(true)
}

const MOD_CONTROL: u16 = 2;

/// Maps Win32 virtual keys on the focused Commit panel into `CommitTreeKey` actions.
pub(crate) fn try_handle_commit_panel_vk(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    virtual_key: u32,
    exact: u16,
) -> Option<bool> {
    if exact == MOD_CONTROL && virtual_key == 0x44 {
        state.shell.commit_drawers.tree_nav.selected_path()?;
        return Some(handle_commit_tree_key(state, CommitTreeKey::OpenDiff).unwrap_or_else(|err| {
            state.shell.notice = Some(err);
            true
        }));
    }
    if exact != 0 {
        return None;
    }
    if virtual_key == 0x1B {
        if state.shell.commit_drawers.active_menu != super::super::menus::CommitMenuKind::None {
            state.shell.commit_drawers.active_menu = super::super::menus::CommitMenuKind::None;
            return Some(true);
        }
        return None;
    }
    let key = match virtual_key {
        0x26 => CommitTreeKey::Up,
        0x28 => CommitTreeKey::Down,
        0x20 => CommitTreeKey::ToggleStage,
        0x0D => CommitTreeKey::OpenDiff,
        0x73 => CommitTreeKey::OpenFile,
        0x2E => CommitTreeKey::RequestDiscard,
        _ => return None,
    };
    Some(handle_commit_tree_key(state, key).unwrap_or_else(|err| {
        state.shell.notice = Some(err);
        true
    }))
}

/// Identifies files newly introduced by a refresh and guarantees none were auto-staged.
#[cfg(test)]
pub(crate) fn newly_added_paths<'a>(
    before: &[ChangeTreeEntry],
    after: &'a [ChangeTreeEntry],
) -> Vec<&'a ChangeTreeEntry> {
    let seen: std::collections::BTreeSet<&str> = before.iter().map(ChangeTreeEntry::path).collect();
    after
        .iter()
        .filter(|entry| !seen.contains(entry.path()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_git::{GitCliRepo, build_change_entries};
    use std::path::PathBuf;
    use std::process::Command;

    struct TempRepo(PathBuf);

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git(dir: &std::path::Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn selection_persists_across_refresh_and_new_files_are_never_auto_checked() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-e8-tree-nav-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let temp = TempRepo(dir);
        git(&temp.0, &["init", "-b", "main"]);
        git(&temp.0, &["config", "user.name", "E8"]);
        git(&temp.0, &["config", "user.email", "e8@kode.local"]);
        git(&temp.0, &["config", "core.autocrlf", "false"]);
        std::fs::write(temp.0.join("a.rs"), "fn a() {}\n").unwrap_or_else(|e| panic!("w: {e}"));
        git(&temp.0, &["add", "a.rs"]);
        git(&temp.0, &["commit", "-m", "init"]);

        // Modify and stage `a.rs`, leave `b.rs` untracked.
        std::fs::write(temp.0.join("a.rs"), "fn a() { 1; }\n").unwrap_or_else(|e| panic!("w: {e}"));
        git(&temp.0, &["add", "a.rs"]);
        std::fs::write(temp.0.join("b.rs"), "fn b() {}\n").unwrap_or_else(|e| panic!("w: {e}"));

        let repo = GitCliRepo::open(&temp.0).unwrap_or_else(|e| panic!("open: {e}"));
        let before = build_change_entries(
            repo.status()
                .unwrap_or_else(|e| panic!("st: {e}"))
                .entries(),
        );
        let mut nav = CommitTreeNav::default();
        let b_entry = before
            .iter()
            .find(|e| e.path() == "b.rs")
            .unwrap_or_else(|| panic!("missing b.rs"));
        nav.select_entry(b_entry);
        assert_eq!(nav.selected_path(), Some("b.rs"));

        // A new file `00_new.rs` appears above `b.rs`; selection stays on `b.rs` and `00_new.rs` is unstaged.
        std::fs::write(temp.0.join("00_new.rs"), "fn z() {}\n")
            .unwrap_or_else(|e| panic!("w: {e}"));
        let after = build_change_entries(
            repo.status()
                .unwrap_or_else(|e| panic!("st: {e}"))
                .entries(),
        );
        nav.reconcile(&after);
        assert_eq!(nav.selected_path(), Some("b.rs"));
        let added = newly_added_paths(&before, &after);
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].path(), "00_new.rs");
        assert_eq!(added[0].stage_state(), StageCheckState::Unstaged);

        // Arrow navigation clamps cleanly and visits every row.
        assert_eq!(nav.step_rows(&after, -1).as_deref(), Some("a.rs"));
        assert_eq!(nav.step_rows(&after, -5).as_deref(), Some("00_new.rs"));
        assert_eq!(nav.step_rows(&after, 10).as_deref(), Some("b.rs"));

        // Removing the selected file clears selection without selecting a sibling unexpectedly.
        std::fs::remove_file(temp.0.join("b.rs")).unwrap_or_else(|e| panic!("rm: {e}"));
        let shrunk = build_change_entries(
            repo.status()
                .unwrap_or_else(|e| panic!("st: {e}"))
                .entries(),
        );
        nav.reconcile(&shrunk);
        assert_eq!(nav.selected_path(), None);
        assert_eq!(nav.step_rows(&[], 1), None);
    }

    fn make_ctrl_d_repo(label: &str) -> TempRepo {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("{label}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let temp = TempRepo(dir);
        git(&temp.0, &["init", "-b", "main"]);
        git(&temp.0, &["config", "user.name", "W30"]);
        git(&temp.0, &["config", "user.email", "w30@kode.local"]);
        git(&temp.0, &["config", "core.autocrlf", "false"]);
        std::fs::write(temp.0.join("alpha.rs"), "fn alpha() {\n    let v = alpha_val + alpha_val;\n}\n")
            .unwrap_or_else(|e| panic!("write base: {e}"));
        git(&temp.0, &["add", "alpha.rs"]);
        git(&temp.0, &["commit", "-m", "init"]);
        std::fs::write(temp.0.join("alpha.rs"), "fn alpha() {\n    let v = alpha_val + alpha_val + 1;\n}\n")
            .unwrap_or_else(|e| panic!("write edit: {e}"));
        temp
    }

    #[test]
    fn ctrl_d_in_commit_panel_opens_diff_without_breaking_editor_ctrl_d() {
        use std::cell::RefCell;
        use std::rc::Rc;
        use kpui::platform::PlatformEvent;
        use kpui::types::WindowId;
        use crate::workbench_app::controller::KodeWorkbench;
        use crate::workbench_app::input::routing::handle_platform_input;
        use crate::workbench_app::messages::WorkbenchState;
        use crate::workbench_app::shell_state::{ActiveInput, PanelId};

        let temp = make_ctrl_d_repo("kode-w30-ctrl-d");
        let ctrl_d = |state: &mut WorkbenchState| {
            handle_platform_input(
                state,
                &PlatformEvent::KeyInput {
                    window: WindowId::INVALID,
                    virtual_key: 0x44,
                    pressed: true,
                    modifiers: MOD_CONTROL,
                },
            )
        };
        let mut wb = KodeWorkbench::new(&temp.0).unwrap_or_else(|e| panic!("wb: {e}"));
        wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("open: {e}"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
        state.shell.activate_panel(PanelId::Commit);
        state.shell.panel_focus = Some(PanelId::Commit);
        state.shell.active_input = ActiveInput::Editor;
        state.shell.w6.explorer_tree_focused = false;
        state.shell.commit_drawers.tree_nav.select_path("alpha.rs");

        // Pressing Ctrl+D while the Commit panel tree has focus opens Side-by-Side Diff.
        assert!(ctrl_d(&mut state));
        {
            let c = state.controller.borrow();
            assert!(c.is_diff_toolbar_active(), "expected diff viewer open after Commit Ctrl+D");
            assert_eq!(c.git_log().diff_layout(), kode_git::DiffViewLayout::SideBySide);
        }

        // Pressing Ctrl+D while ActiveInput::Commit is focused with a selected file also opens Diff.
        {
            let mut c = state.controller.borrow_mut();
            c.git_log_mut().close_diff();
            c.sync_diff_active();
        }
        state.shell.active_input = ActiveInput::Commit;
        assert!(ctrl_d(&mut state));
        assert!(state.controller.borrow().is_diff_toolbar_active());

        // Switching focus back to the Editor preserves Ctrl+D select-next-occurrence under VsCode preset.
        {
            let mut c = state.controller.borrow_mut();
            c.git_log_mut().close_diff();
            c.sync_diff_active();
        }
        state.shell.w6.keymap_preset = crate::workbench_app::picker::KeymapPreset::VsCode;
        state.shell.activate_panel(PanelId::Project);
        state.shell.panel_focus = None;
        state.shell.active_input = ActiveInput::Editor;
        state.shell.w6.explorer_tree_focused = false;
        let text = state.controller.borrow().active_buffer_text().unwrap_or_default();
        let pos = text.find("alpha_val").unwrap_or(0) as u64;
        state.controller.borrow_mut().place_cursor_at_byte(pos + 2, false);
        assert!(ctrl_d(&mut state));
        assert!(ctrl_d(&mut state));
        assert!(state.shell.w6.multi_cursor_count >= 2);
        assert!(!state.controller.borrow().is_diff_toolbar_active());
    }
}
