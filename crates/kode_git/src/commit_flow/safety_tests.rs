// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and real-repository tests for Wave 23 Git safety, conflict ops, and reflog recovery.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::git::GitCliRepo;

use super::commit::RepoOpState;
use super::reflog::{DEFAULT_REFLOG_LIMIT, load_reflog, parse_reflog_output};
use super::safety::{
    ActiveGitOp, FileContentStamp, RepoMutationGuard, SnapshotGate, StalenessError,
    abort_active_op, continue_active_op, detect_active_git_op, mark_conflict_resolved,
    parse_porcelain_v2_unmerged, repo_root_hash, skip_active_op,
};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempRepo {
    root: PathBuf,
}

impl TempRepo {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w23-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let repo = Self { root };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode Test"]);
        repo.git(&["config", "user.email", "test@example.invalid"]);
        repo
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(&self.root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn git_allow_fail(&self, args: &[&str]) -> bool {
        Command::new("git")
            .current_dir(&self.root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    }

    fn open(&self) -> GitCliRepo {
        GitCliRepo::open(&self.root).unwrap()
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn snapshot_gate_drops_stale_and_cross_repo_results() {
    let repo_a = Path::new("C:/work/kpui");
    let repo_b = Path::new("C:/work/kode");

    let mut gate = SnapshotGate::for_repo(repo_a);
    let s1 = gate.issue(repo_a);
    let s2 = gate.issue(repo_a);
    assert!(s2.generation() > s1.generation());
    assert!(!gate.accept(s1), "older generation must be dropped");
    assert!(gate.accept(s2), "latest generation must be accepted");
    assert_eq!(gate.applied_stamp(), Some(s2));

    let s_b = gate.issue(repo_b);
    assert!(!gate.accept(s2), "previous repo stamp must be dropped after switch");
    assert_ne!(s_b.repo_id(), s2.repo_id());
    assert!(gate.accept(s_b));

    let alt_slash = Path::new("C:\\work\\kode\\");
    assert_eq!(repo_root_hash(repo_b), repo_root_hash(alt_slash));
}

#[test]
fn mutation_guard_rejects_head_move_and_index_change() {
    let tmp = TempRepo::new("guard");
    tmp.write("a.txt", "v1\n");
    tmp.git(&["add", "a.txt"]);
    tmp.git(&["commit", "-m", "initial"]);

    let repo = tmp.open();
    let guard = RepoMutationGuard::capture(&repo).unwrap();
    assert!(guard.verify_against(&repo).is_ok());

    // Changing only the worktree keeps HEAD and index fresh.
    tmp.write("a.txt", "v2-worktree\n");
    assert!(guard.verify_against(&repo).is_ok());

    // External staging mutates the index fingerprint.
    tmp.git(&["add", "a.txt"]);
    assert!(matches!(
        guard.verify_against(&repo),
        Err(Ok(StalenessError::IndexChanged))
    ));

    // Re-capture after stage, then move HEAD externally.
    let guard2 = RepoMutationGuard::capture(&repo).unwrap();
    tmp.git(&["commit", "-m", "external move"]);
    assert!(matches!(
        guard2.verify_against(&repo),
        Err(Ok(StalenessError::HeadMoved { .. }))
    ));
}

#[test]
fn file_content_stamp_detects_external_disk_edit() {
    let tmp = TempRepo::new("stamp");
    tmp.write("conflict.txt", "resolved line\n");
    let path = tmp.root.join("conflict.txt");
    let stamp = FileContentStamp::capture(&path).unwrap();
    assert!(stamp.verify_matches(&path).is_ok());

    tmp.write("conflict.txt", "externally modified!\n");
    assert!(matches!(
        stamp.verify_matches(&path),
        Err(StalenessError::FileChangedOnDisk { .. })
    ));
}

#[test]
fn parse_porcelain_v2_unmerged_handles_spaces_renames_and_unicode() {
    let bytes = b"# branch.oid 0123456789abcdef0123456789abcdef01234567\0\
1 .M N... 100644 100644 100644 aaa bbb src/normal.rs\0\
2 R. N... 100644 100644 100644 aaa bbb R100 new.rs\0u fake orig.rs\0\
u UU N... 100644 100644 100644 100644 a1 b2 c3 src/conflict file.rs\0\
u AA N... 100644 100644 100644 100644 a1 b2 c3 docs/\xe4\xb8\xad\xe6\x96\x87.md\0\
? untracked.txt\0";
    let unmerged = parse_porcelain_v2_unmerged(bytes);
    assert_eq!(
        unmerged,
        vec![
            "docs/中文.md".to_owned(),
            "src/conflict file.rs".to_owned()
        ]
    );
}

#[test]
fn detects_merge_rebase_cherry_pick_and_resolves_or_aborts() {
    let tmp = TempRepo::new("ops");
    tmp.write("f.txt", "base\n");
    tmp.git(&["add", "f.txt"]);
    tmp.git(&["commit", "-m", "base"]);

    tmp.git(&["checkout", "-b", "topic"]);
    tmp.write("f.txt", "topic\n");
    tmp.git(&["commit", "-am", "topic change"]);

    tmp.git(&["checkout", "main"]);
    tmp.write("f.txt", "main\n");
    tmp.git(&["commit", "-am", "main change"]);

    let repo = tmp.open();
    assert!(detect_active_git_op(&repo).unwrap().is_normal());

    // Trigger a real merge conflict.
    assert!(!tmp.git_allow_fail(&["merge", "topic"]));
    let active = detect_active_git_op(&repo).unwrap();
    assert_eq!(active.kind, RepoOpState::Merge);
    assert_eq!(active.unmerged_paths, vec!["f.txt".to_owned()]);
    assert!(active.can_continue);
    assert!(!active.can_skip);
    assert!(active.can_abort);

    // Continue refuses while unmerged paths remain.
    assert!(continue_active_op(&repo).is_err());

    // Stale-on-disk stamp refuses mark_conflict_resolved.
    let f_path = tmp.root.join("f.txt");
    let old_stamp = FileContentStamp::capture(&f_path).unwrap();
    tmp.write("f.txt", "resolved\n");
    assert!(mark_conflict_resolved(&repo, "f.txt", Some(old_stamp)).is_err());

    // Fresh stamp marks resolved cleanly, then abort restores clean state.
    let fresh_stamp = FileContentStamp::capture(&f_path).unwrap();
    mark_conflict_resolved(&repo, "f.txt", Some(fresh_stamp)).unwrap();
    let after_resolve = detect_active_git_op(&repo).unwrap();
    assert!(after_resolve.unmerged_paths.is_empty());
    abort_active_op(&repo).unwrap();
    assert!(detect_active_git_op(&repo).unwrap().is_normal());

    // Verify rebase-merge exposes Skip capability.
    let git_dir = repo.git_dir();
    std::fs::create_dir_all(git_dir.join("rebase-merge")).unwrap();
    let rb = detect_active_git_op(&repo).unwrap();
    assert_eq!(rb.kind, RepoOpState::Rebase);
    assert!(rb.can_skip);
    assert!(rb.can_continue);
    assert!(rb.can_abort);
    let _ = std::fs::remove_dir_all(git_dir.join("rebase-merge"));

    // Verify CHERRY_PICK_HEAD detection.
    std::fs::write(git_dir.join("CHERRY_PICK_HEAD"), "0123456789abcdef0123456789abcdef01234567\n")
        .unwrap();
    let cp = detect_active_git_op(&repo).unwrap();
    assert_eq!(cp.kind, RepoOpState::CherryPick);
    assert!(!cp.can_skip);
    assert!(cp.can_abort);
    let _ = std::fs::remove_file(git_dir.join("CHERRY_PICK_HEAD"));

    // Skip outside rebase/am is rejected.
    assert!(skip_active_op(&repo).is_err());

    // Helper check for ActiveGitOp flags.
    let am = ActiveGitOp::from_state(RepoOpState::ApplyMailbox, Vec::new());
    assert!(am.can_skip && am.can_continue && am.can_abort);
}

#[test]
fn parses_and_loads_real_git_reflog_entries() {
    let sample = "0123456789abcdef0123456789abcdef01234567\x1f0123456\x1fHEAD@{0}\x1fcommit: feat: handle colons: 中文\x1f2026-12-30 11:22:33 +0800\n\
fedcba9876543210fedcba9876543210fedcba98\x1ffedcba9\x1fHEAD@{1}\x1fcheckout: moving from main to feat\x1f2026-12-29 09:05:10 +0800\n";
    let parsed = parse_reflog_output(sample);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].selector, "HEAD@{0}");
    assert_eq!(parsed[0].short_oid, "0123456");
    assert_eq!(parsed[0].action, "commit");
    assert_eq!(parsed[0].subject, "feat: handle colons: 中文");
    assert_eq!(parsed[0].timestamp, "2026-12-30 11:22");
    assert_eq!(parsed[1].action, "checkout");

    let empty = TempRepo::new("reflog-empty");
    assert!(load_reflog(&empty.open(), DEFAULT_REFLOG_LIMIT).unwrap().is_empty());

    let tmp = TempRepo::new("reflog");
    tmp.write("a.txt", "one\n");
    tmp.git(&["add", "a.txt"]);
    tmp.git(&["commit", "-m", "first commit"]);
    tmp.write("a.txt", "two\n");
    tmp.git(&["commit", "-am", "second commit"]);

    let loaded = load_reflog(&tmp.open(), DEFAULT_REFLOG_LIMIT).unwrap();
    assert!(loaded.len() >= 2);
    assert_eq!(loaded[0].selector, "HEAD@{0}");
    assert_eq!(loaded[0].subject, "second commit");
    assert_eq!(loaded[1].subject, "first commit");
}
