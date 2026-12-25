// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end Phase 5b Git workflow integration tests against real temporary Git repositories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use kode_buffer::DocumentRevision;

use crate::RepositoryRevision;
use crate::commit_flow::{
    CommitPreflightSnapshot, StageCheckState, build_change_entries, checkout_branch,
    commit_checked, create_branch, list_branches, stage_whole_files, unstage_whole_files,
};
use crate::diff::SideBySideView;
use crate::diff_engine::{DiffCompareMode, DiffWhitespacePolicy, compute_repo_diff_document};
use crate::git::GitCliRepo;
use crate::trust::{RepoTrustState, audit_config_str, safe_readonly_git_args};
use kpui::types::DocPx;

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(label: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-feat2-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let repo = Self(dir);
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode Tester"]);
        repo.git(&["config", "user.email", "tester@example.invalid"]);
        repo
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn git(&self, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd
            .arg("-C")
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {:?} spawn failed: {e}", args));
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn full_git_workflow_stage_commit_diff_branch_and_trust_isolation() {
    let temp = TempRepo::new("workflow");
    let file_path = temp.path().join("notes.txt");
    fs::write(&file_path, "line 1\nline 2\nline 3\n").unwrap_or_else(|e| panic!("{e}"));
    temp.git(&["add", "notes.txt"]);
    temp.git(&["commit", "-m", "initial"]);

    let repo = GitCliRepo::open(temp.path()).unwrap_or_else(|e| panic!("open failed: {e}"));

    // 1. Modify tracked file + create untracked file -> verify tri-state status entries.
    fs::write(&file_path, "line 1\nline 2 edited\nline 3\n").unwrap_or_else(|e| panic!("{e}"));
    fs::write(temp.path().join("extra.txt"), "hello\n").unwrap_or_else(|e| panic!("{e}"));
    let snap = repo.status().unwrap_or_else(|e| panic!("status failed: {e}"));
    let entries = build_change_entries(snap.entries());
    assert!(entries.iter().any(|e| e.path() == "notes.txt" && e.stage_state() == StageCheckState::Unstaged));
    assert!(entries.iter().any(|e| e.path() == "extra.txt" && e.is_untracked()));

    // 2. Side-by-side worktree diff + repo diff document.
    let diff = repo
        .diff_worktree(
            "notes.txt",
            "line 1\nline 2 edited\nline 3\n",
            DocumentRevision::new(1),
        )
        .unwrap_or_else(|e| panic!("diff_worktree failed: {e}"));
    let side = SideBySideView::new(diff.snapshot(), DocPx(20.0))
        .unwrap_or_else(|e| panic!("side-by-side failed: {e:?}"));
    assert!(side.virtual_index().row_count() > 0);
    let diff_doc = compute_repo_diff_document(
        &repo,
        1,
        "notes.txt",
        DiffCompareMode::IndexVsWorktree,
        DiffWhitespacePolicy::Exact,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("compute_repo_diff_document failed: {e}"));
    assert!(!diff_doc.visible_rows().is_empty());

    // 3. Stage & unstage file cleanly, then re-stage and commit via preflight guard.
    stage_whole_files(&repo, &["notes.txt".to_owned()]).unwrap_or_else(|e| panic!("{e}"));
    let staged_snap = repo.status().unwrap_or_else(|e| panic!("{e}"));
    assert!(
        build_change_entries(staged_snap.entries())
            .iter()
            .any(|e| e.path() == "notes.txt" && e.stage_state() == StageCheckState::FullyStaged)
    );
    unstage_whole_files(&repo, &["notes.txt".to_owned()]).unwrap_or_else(|e| panic!("{e}"));
    stage_whole_files(&repo, &["notes.txt".to_owned()]).unwrap_or_else(|e| panic!("{e}"));

    let (_, preflight) = CommitPreflightSnapshot::capture_reviewed(&repo)
        .unwrap_or_else(|e| panic!("preflight failed: {e}"));
    let commit = commit_checked(&repo, &preflight, "update notes", false)
        .unwrap_or_else(|e| panic!("commit failed: {e}"));
    assert!(commit.oid().as_str().len() >= 40);

    // 4. Branch list, create, and switch.
    let branches = list_branches(&repo).unwrap_or_else(|e| panic!("list_branches failed: {e}"));
    assert_eq!(branches.current_branch(), Some("main"));
    create_branch(&repo, "feature/phase5b", None, true)
        .unwrap_or_else(|e| panic!("create_branch failed: {e}"));
    let after_create = list_branches(&repo).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(after_create.current_branch(), Some("feature/phase5b"));
    let _ = checkout_branch(&repo, "main").unwrap_or_else(|e| panic!("{e}"));
    let after_back = list_branches(&repo).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(after_back.current_branch(), Some("main"));

    // 5. Repository trust config audit neutralizes dangerous keys.
    let trust = audit_config_str("[core]\n\tfsmonitor = evil.sh\n");
    assert!(matches!(trust, RepoTrustState::Untrusted { .. }));
    assert!(trust.requires_safe_isolation());
    let safe_args = safe_readonly_git_args(temp.path());
    assert!(
        safe_args
            .iter()
            .any(|arg| arg.to_string_lossy().contains("core.fsmonitor=false"))
    );
}
