// @author kongweiguang

//! E8 UI/controller parity tests: blockers, Amend pushed warning, drafts, history, partial folder safety, and 1,000-file tree.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use kode_git::{GitCliRepo, StageCheckState, build_change_entries};

use super::super::composer::CommitComposerState;
use super::super::composer::hints::{
    CommitBlocker, CommitBlockerInput, UndoImpactInput, UndoImpactSummary, evaluate_commit_blocker,
    is_head_already_pushed,
};
use super::super::tree::commit_tree_row_count;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::shell_state::{CommitGroup, ListViewport};

struct E8UiRepo(PathBuf);

impl E8UiRepo {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("kode-e8-ui-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let repo = Self(dir);
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode E8"]);
        repo.git(&["config", "user.email", "e8@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(&self, rel: &str, text: &str) {
        let full = self.0.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        std::fs::write(full, text).unwrap_or_else(|e| panic!("write {rel}: {e}"));
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for E8UiRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn commit_blocker_prioritizes_conflicts_nothing_staged_empty_message_and_dirty_files() {
    let temp = E8UiRepo::new("blockers");
    temp.write("a.rs", "base\n");
    temp.git(&["add", "a.rs"]);
    temp.git(&["commit", "-m", "base"]);
    temp.write("a.rs", "changed\n");

    let repo = GitCliRepo::open(temp.path()).unwrap_or_else(|e| panic!("open: {e}"));
    let unstaged = build_change_entries(
        repo.status()
            .unwrap_or_else(|e| panic!("st: {e}"))
            .entries(),
    );

    // Nothing staged.
    assert_eq!(
        evaluate_commit_blocker(CommitBlockerInput {
            entries: &unstaged,
            message: "feat: x",
            amend: false,
            has_head: true,
            first_dirty_staged_path: None,
        }),
        Some(CommitBlocker::NothingStaged)
    );

    // Stage a.rs -> empty message blocks next.
    temp.git(&["add", "a.rs"]);
    let staged = build_change_entries(
        repo.status()
            .unwrap_or_else(|e| panic!("st: {e}"))
            .entries(),
    );
    assert_eq!(
        evaluate_commit_blocker(CommitBlockerInput {
            entries: &staged,
            message: "   \n ",
            amend: false,
            has_head: true,
            first_dirty_staged_path: None,
        }),
        Some(CommitBlocker::EmptyMessage)
    );

    // Message present + dirty open staged file -> warns dirty file.
    assert_eq!(
        evaluate_commit_blocker(CommitBlockerInput {
            entries: &staged,
            message: "feat: x",
            amend: false,
            has_head: true,
            first_dirty_staged_path: Some("a.rs"),
        }),
        Some(CommitBlocker::DirtyStagedFiles {
            first_path: "a.rs".to_owned(),
        })
    );

    // Ready when clean & message non-empty.
    assert_eq!(
        evaluate_commit_blocker(CommitBlockerInput {
            entries: &staged,
            message: "feat: x",
            amend: false,
            has_head: true,
            first_dirty_staged_path: None,
        }),
        None
    );

    // Amend pushed warning and undo impact summary.
    assert!(is_head_already_pushed(true, 0));
    assert!(!is_head_already_pushed(true, 1));
    assert!(!is_head_already_pushed(false, 0));
    let impact = UndoImpactSummary::from_inputs(UndoImpactInput {
        short_oid: Some("abc1234".to_owned()),
        subject: Some("feat: head".to_owned()),
        has_partial_staging: true,
        has_upstream: true,
        ahead_of_upstream: 0,
        has_parent: true,
    });
    assert!(impact.already_pushed);
    assert!(impact.has_partial_staging);
    assert!(!impact.is_root_commit);
}

#[test]
fn per_repo_drafts_and_history_recall_preserve_unsent_messages() {
    let mut composer = CommitComposerState::new();
    let repo_a = PathBuf::from("C:/repos/alpha");
    let repo_b = PathBuf::from("C:/repos/beta");

    composer.switch_repository_draft(repo_a.clone(), 1);
    composer.replace_all("draft for alpha", 2);
    composer.switch_repository_draft(repo_b.clone(), 3);
    assert_eq!(composer.text(), "");
    composer.replace_all("draft for beta", 4);

    // Switching back restores alpha's draft losslessly.
    composer.switch_repository_draft(repo_a.clone(), 5);
    assert_eq!(composer.text(), "draft for alpha");
    assert_eq!(composer.repo_drafts.get(&repo_b), Some("draft for beta"));

    // History recall walks backward & forward without losing unsent draft.
    composer.record_history("feat: first");
    composer.record_history("fix: second");
    assert_eq!(composer.last_message(), Some("fix: second"));
    assert!(composer.recall_history_prev(6));
    assert_eq!(composer.text(), "fix: second");
    assert!(composer.recall_history_prev(7));
    assert_eq!(composer.text(), "feat: first");
    assert!(!composer.recall_history_prev(8));
    assert!(composer.recall_history_next(9));
    assert_eq!(composer.text(), "fix: second");
    assert!(composer.recall_history_next(10));
    assert_eq!(composer.text(), "draft for alpha");

    // Successful commit clears ONLY repo_a's draft, leaving repo_b intact.
    composer.clear_after_commit("feat: shipped alpha");
    assert_eq!(composer.text(), "");
    assert_eq!(composer.repo_drafts.get(&repo_a), None);
    assert_eq!(composer.repo_drafts.get(&repo_b), Some("draft for beta"));
}

#[test]
fn toggle_stage_folder_never_clobbers_partial_hunk_staging() {
    let temp = E8UiRepo::new("partial-folder");
    temp.write("src/partial.rs", "l1\nl2\nl3\nl4\nl5\nl6\n");
    temp.write("src/clean_mod.rs", "orig\n");
    temp.git(&["add", "-A"]);
    temp.git(&["commit", "-m", "base"]);

    // Partially stage `src/partial.rs` (index differs from BOTH HEAD and worktree).
    temp.write("src/partial.rs", "l1\nl2_staged\nl3\nl4\nl5\nl6\n");
    temp.git(&["add", "src/partial.rs"]);
    temp.write("src/partial.rs", "l1\nl2_staged\nl3\nl4\nl5_unstaged\nl6\n");
    // Unstaged modification in sibling `src/clean_mod.rs`.
    temp.write("src/clean_mod.rs", "updated\n");

    let mut wb = KodeWorkbench::new(temp.path()).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.refresh_git_state();
    assert_eq!(
        wb.stage_state_for("src/partial.rs"),
        Some(StageCheckState::PartiallyStaged)
    );
    assert_eq!(
        wb.stage_state_for("src/clean_mod.rs"),
        Some(StageCheckState::Unstaged)
    );

    // Toggling folder stages sibling `src/clean_mod.rs` while leaving `src/partial.rs` partially staged.
    wb.toggle_stage_folder("src")
        .unwrap_or_else(|e| panic!("toggle folder: {e}"));
    assert_eq!(
        wb.stage_state_for("src/clean_mod.rs"),
        Some(StageCheckState::FullyStaged)
    );
    assert_eq!(
        wb.stage_state_for("src/partial.rs"),
        Some(StageCheckState::PartiallyStaged),
        "folder toggle must NEVER clobber existing partial hunk staging"
    );
    assert_eq!(
        temp.git(&["show", ":src/partial.rs"]),
        "l1\nl2_staged\nl3\nl4\nl5\nl6\n"
    );
}

#[test]
fn thousand_file_commit_tree_viewport_scroll_stays_bounded() {
    let temp = E8UiRepo::new("tree-1k");
    temp.write("seed.rs", "fn main() {}\n");
    temp.git(&["add", "seed.rs"]);
    temp.git(&["commit", "-m", "seed"]);
    for idx in 0..1_000_usize {
        temp.write(
            &format!("mod_{:02}/item_{idx:04}.rs", idx / 25),
            "pub fn f() {}\n",
        );
    }
    let repo = GitCliRepo::open(temp.path()).unwrap_or_else(|e| panic!("open: {e}"));
    let entries = build_change_entries(
        repo.status()
            .unwrap_or_else(|e| panic!("st: {e}"))
            .entries(),
    );
    assert_eq!(entries.len(), 1_000);

    let flat_count = commit_tree_row_count(&entries, CommitGroup::Flat, &BTreeSet::new(), false);
    let dir_count = commit_tree_row_count(&entries, CommitGroup::Directory, &BTreeSet::new(), false);
    // Includes the single `Unversioned Files (1000)` root bucket header row.
    assert_eq!(flat_count, 1_001);
    assert_eq!(dir_count, 1_041);

    let vp_mid = ListViewport::new(500, 24, 2, dir_count);
    // Middle window includes trailing overscan (24 visible rows + 2 overscan).
    assert_eq!(vp_mid.visible_range().len(), 26);
    let vp_end = ListViewport::new(1_041, 24, 2, dir_count);
    assert_eq!(vp_end.visible_range().end, 1_041);
}
