// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for Wave 23 per-repo drafts, async `(repo_id, generation)` gating, and HEAD guard.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_git::RepoOpState;
use kode_git::commit_flow::reflog::ReflogEntry;
use kode_git::commit_flow::safety::ActiveGitOp;

use super::{CommitDraftMap, W23GitSafetyUi};
use crate::workbench_app::controller::KodeWorkbench;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempRepo {
    root: PathBuf,
}

impl TempRepo {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-app-w23-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let repo = Self { root };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode Test"]);
        repo.git(&["config", "user.email", "test@example.invalid"]);
        repo.write("main.txt", "v1\n");
        repo.git(&["add", "main.txt"]);
        repo.git(&["commit", "-m", "init"]);
        repo
    }

    fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.root.join(rel), text).unwrap();
    }

    fn git(&self, args: &[&str]) {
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
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn per_repo_commit_drafts_survive_multi_repo_switches() {
    let mut drafts = CommitDraftMap::default();
    let kpui = Path::new("C:/work/kpui");
    let kode = Path::new("C:/work/kode");
    let docs = Path::new("C:/work/kpui-docs");
    let gh = Path::new("C:/work/.github");

    assert_eq!(drafts.switch_repo(None, kpui, ""), "");
    assert_eq!(drafts.switch_repo(Some(kpui), kode, "feat(layout): wip"), "");
    assert_eq!(drafts.switch_repo(Some(kode), docs, "fix(git): guard"), "");
    assert_eq!(drafts.switch_repo(Some(docs), gh, "docs: update guide"), "");
    assert_eq!(drafts.switch_repo(Some(gh), kpui, "ci: tweak"), "feat(layout): wip");
    assert_eq!(drafts.switch_repo(Some(kpui), kode, "feat(layout): wip2"), "fix(git): guard");
    assert_eq!(drafts.load(docs), "docs: update guide");
    assert_eq!(drafts.load(gh), "ci: tweak");
    assert_eq!(drafts.len(), 4);

    drafts.clear(kode);
    assert_eq!(drafts.load(kode), "");
    assert_eq!(drafts.len(), 3);
}

#[test]
fn w23_ui_drops_stale_op_and_reflog_generations() {
    let mut ui = W23GitSafetyUi::default();
    let repo_a = Path::new("C:/work/kpui");
    let repo_b = Path::new("C:/work/kode");

    let op1 = ui.op_gate.issue(repo_a);
    let op2 = ui.op_gate.issue(repo_a);
    assert!(!ui.apply_op_snapshot(op1, ActiveGitOp::from_state(RepoOpState::Merge, vec![])));
    assert!(ui.active_op.is_normal());
    assert!(ui.apply_op_snapshot(op2, ActiveGitOp::from_state(RepoOpState::Rebase, vec![])));
    assert_eq!(ui.active_op.kind, RepoOpState::Rebase);

    let rf1 = ui.reflog_gate.issue(repo_a);
    let rf2 = ui.reflog_gate.issue(repo_b);
    let sample = vec![ReflogEntry {
        oid: "abc1234567890".to_owned(),
        short_oid: "abc1234".to_owned(),
        selector: "HEAD@{0}".to_owned(),
        action: "commit".to_owned(),
        subject: "latest".to_owned(),
        timestamp: "2026-12-30 10:00".to_owned(),
    }];
    assert!(!ui.apply_reflog_snapshot_with_limit(rf1, 50, Ok(sample.clone())));
    assert!(ui.reflog_entries.is_empty());
    assert!(ui.apply_reflog_snapshot_with_limit(rf2, 50, Ok(sample)));
    assert_eq!(ui.reflog_entries.len(), 1);
}

#[test]
fn stage_file_disk_rejects_external_head_move_and_refreshes() {
    let tmp = TempRepo::new();
    let mut wb = KodeWorkbench::new(&tmp.root).unwrap();

    // External commit moves HEAD behind the workbench's reviewed preflight.
    tmp.write("main.txt", "external commit\n");
    tmp.git(&["commit", "-am", "external"]);

    let err = wb.stage_file_disk("main.txt").unwrap_err();
    assert!(!err.is_empty(), "expected stale HEAD rejection error");

    // After refresh triggered by rejection, staging a fresh worktree edit succeeds cleanly.
    tmp.write("main.txt", "fresh edit\n");
    wb.stage_file_disk("main.txt").unwrap();
}

#[test]
fn w23_reflog_filter_and_pagination_behave_boundedly() {
    let mut ui = W23GitSafetyUi::default();
    assert_eq!(ui.effective_reflog_limit(), 50);
    assert_eq!(ui.grow_reflog_limit(), Some(100));
    assert_eq!(ui.effective_reflog_limit(), 100);
    ui.reflog_fetch_limit = 500;
    assert_eq!(ui.grow_reflog_limit(), None);

    let entry = ReflogEntry {
        oid: "deadbeef0123456789abcdef".to_owned(),
        short_oid: "deadbee".to_owned(),
        selector: "HEAD@{3}".to_owned(),
        action: "commit".to_owned(),
        subject: "Fix Reflog Paging".to_owned(),
        timestamp: "2026-12-30 10:00".to_owned(),
    };
    assert!(W23GitSafetyUi::reflog_matches(&entry, ""));
    assert!(W23GitSafetyUi::reflog_matches(&entry, "head@{3}"));
    assert!(W23GitSafetyUi::reflog_matches(&entry, "DEADBEE"));
    assert!(W23GitSafetyUi::reflog_matches(&entry, "paging"));
    assert!(!W23GitSafetyUi::reflog_matches(&entry, "missing-token"));

    let repo = Path::new("C:/work/kode");
    let stamp = ui.reflog_gate.issue(repo);
    let page: Vec<ReflogEntry> = (0..50)
        .map(|i| ReflogEntry {
            oid: format!("{i:040x}"),
            short_oid: format!("{i:07x}"),
            selector: format!("HEAD@{{{i}}}"),
            action: "commit".to_owned(),
            subject: format!("msg {i}"),
            timestamp: "2026-12-30 10:00".to_owned(),
        })
        .collect();
    assert!(ui.apply_reflog_snapshot_with_limit(stamp, 50, Ok(page.clone())));
    assert!(ui.reflog_has_more);

    let stamp_max = ui.reflog_gate.issue(repo);
    assert!(ui.apply_reflog_snapshot_with_limit(stamp_max, 500, Ok(page)));
    assert!(!ui.reflog_has_more);
}
