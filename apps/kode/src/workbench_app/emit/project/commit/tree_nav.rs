// @author kongweiguang
#![deny(unsafe_code)]

//! Keyboard navigation and refresh-stable selection state for the Commit changes tree.

use kode_git::{ChangeTreeEntry, StageCheckState};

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
}
