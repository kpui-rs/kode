// @author kongweiguang

//! E8 real-`git` parity tests: rename, delete+recreate, chmod, CRLF/EOF, signing, fenced line patch, and 1,000 files.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kode_buffer::DocumentRevision;

use super::super::{
    ChangeTreeEntry, StageCheckState, aggregate_folder_states, build_change_entries,
};
use super::commit::{
    CommitMode, capture_commit_preflight, commit_checked, commit_checked_with_hooks,
};
use crate::RepositoryRevision;
use crate::diff::line_patch::{
    LinePatchApplyError, LinePatchFence, LinePatchRequest, PatchDirection, apply_fenced_line_patch,
    collect_selectable_lines,
};
use crate::git::GitCliRepo;

struct E8TempRepo(PathBuf);

impl E8TempRepo {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-e8-parity-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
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
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let full = self.0.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent failed: {e}"));
        }
        fs::write(full, bytes).unwrap_or_else(|e| panic!("write {rel} failed: {e}"));
    }

    fn open(&self) -> GitCliRepo {
        GitCliRepo::open(&self.0).unwrap_or_else(|e| panic!("open repo failed: {e}"))
    }

    fn commit_count(&self) -> usize {
        self.git(&["rev-list", "--count", "HEAD"])
            .trim()
            .parse()
            .unwrap_or_else(|e| panic!("parse commit count failed: {e}"))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for E8TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rename_delete_recreate_and_executable_mode_match_git_cli() {
    let temp = E8TempRepo::new("modes");
    temp.write("old.rs", b"fn moved() {}\n");
    temp.write("replace.rs", b"old body\n");
    temp.write("run.sh", b"#!/bin/sh\necho hi\n");
    temp.git(&["add", "-A"]);
    temp.git(&["commit", "-m", "base"]);

    // Rename tracked file.
    temp.git(&["mv", "old.rs", "new.rs"]);
    // Delete and recreate tracked file with brand-new content.
    fs::remove_file(temp.path().join("replace.rs")).unwrap_or_else(|e| panic!("rm: {e}"));
    temp.write("replace.rs", b"new recreated body\n");
    // Flip executable bit in index (`100644` -> `100755`).
    temp.git(&["update-index", "--chmod=+x", "run.sh"]);

    let repo = temp.open();
    let status = repo.status().unwrap_or_else(|e| panic!("status: {e}"));
    let entries = build_change_entries(status.entries());

    let renamed = entries
        .iter()
        .find(|e| e.path() == "new.rs")
        .unwrap_or_else(|| panic!("missing renamed entry new.rs in {entries:?}"));
    assert_eq!(renamed.stage_state(), StageCheckState::FullyStaged);
    assert!(
        renamed.badge().contains('R'),
        "expected rename badge, got {}",
        renamed.badge()
    );

    let recreated = entries
        .iter()
        .find(|e| e.path() == "replace.rs")
        .unwrap_or_else(|| panic!("missing recreated entry replace.rs"));
    assert_eq!(recreated.stage_state(), StageCheckState::Unstaged);

    let exec = entries
        .iter()
        .find(|e| e.path() == "run.sh")
        .unwrap_or_else(|| panic!("missing executable entry run.sh"));
    assert_eq!(exec.stage_state(), StageCheckState::FullyStaged);

    let cached_diff = temp.git(&["diff", "--cached"]);
    assert!(cached_diff.contains("rename to new.rs"), "{cached_diff}");
    assert!(
        cached_diff.contains("new file mode 100755") || cached_diff.contains("new mode 100755"),
        "{cached_diff}"
    );
}

fn setup_crlf_line_patch_fixture(
    tag: &str,
) -> (E8TempRepo, &'static str, &'static str, BTreeSet<usize>) {
    let temp = E8TempRepo::new(tag);
    let base = "line1\r\nline2_old\r\nline3\r\nline4_old";
    let edited = "line1\r\nline2_new\r\nline3\r\nline4_new";
    temp.write("crlf.txt", base.as_bytes());
    temp.git(&["add", "crlf.txt"]);
    temp.git(&["commit", "-m", "crlf base"]);
    temp.write("crlf.txt", edited.as_bytes());
    let selected: BTreeSet<usize> = collect_selectable_lines(base, edited)
        .iter()
        .filter(|l| l.text.contains("line2_"))
        .map(|l| l.index)
        .collect();
    assert_eq!(selected.len(), 2);
    (temp, base, edited, selected)
}

#[test]
fn fenced_line_patch_rejects_revision_and_worktree_drift() {
    let (temp, base, edited, selected) = setup_crlf_line_patch_fixture("line-drift");
    let repo = temp.open();
    let repo_rev = RepositoryRevision::new(1);
    let doc_rev = DocumentRevision::new(1);
    let fence = LinePatchFence::capture(&repo, "crlf.txt", repo_rev, doc_rev)
        .unwrap_or_else(|e| panic!("capture fence: {e}"));

    let err_repo = apply_fenced_line_patch(
        &repo,
        LinePatchRequest {
            relative_path: "crlf.txt",
            fence: &fence,
            actual_repo_rev: RepositoryRevision::new(2),
            actual_doc_rev: doc_rev,
            old_text: base,
            new_text: edited,
            selected_indices: &selected,
            direction: PatchDirection::Stage,
        },
    );
    assert!(matches!(
        err_repo,
        Err(LinePatchApplyError::RepositoryRevisionDrift { .. })
    ));

    let err_doc = apply_fenced_line_patch(
        &repo,
        LinePatchRequest {
            relative_path: "crlf.txt",
            fence: &fence,
            actual_repo_rev: repo_rev,
            actual_doc_rev: DocumentRevision::new(2),
            old_text: base,
            new_text: edited,
            selected_indices: &selected,
            direction: PatchDirection::Stage,
        },
    );
    assert!(matches!(
        err_doc,
        Err(LinePatchApplyError::DocumentRevisionDrift { .. })
    ));

    temp.write("crlf.txt", b"line1\r\nline2_external\r\nline3\r\nline4_new");
    let err_wt = apply_fenced_line_patch(
        &repo,
        LinePatchRequest {
            relative_path: "crlf.txt",
            fence: &fence,
            actual_repo_rev: repo_rev,
            actual_doc_rev: doc_rev,
            old_text: base,
            new_text: edited,
            selected_indices: &selected,
            direction: PatchDirection::Stage,
        },
    );
    assert!(matches!(err_wt, Err(LinePatchApplyError::WorktreeChanged)));
    assert!(temp.git(&["diff", "--cached"]).is_empty());
}

#[test]
fn fenced_line_patch_preserves_crlf_and_no_eof_newline() {
    let (temp, base, edited, selected) = setup_crlf_line_patch_fixture("line-crlf");
    let repo = temp.open();
    let repo_rev = RepositoryRevision::new(2);
    let doc_rev = DocumentRevision::new(1);
    let fresh_fence = LinePatchFence::capture(&repo, "crlf.txt", repo_rev, doc_rev)
        .unwrap_or_else(|e| panic!("fresh fence: {e}"));
    apply_fenced_line_patch(
        &repo,
        LinePatchRequest {
            relative_path: "crlf.txt",
            fence: &fresh_fence,
            actual_repo_rev: repo_rev,
            actual_doc_rev: doc_rev,
            old_text: base,
            new_text: edited,
            selected_indices: &selected,
            direction: PatchDirection::Stage,
        },
    )
    .unwrap_or_else(|e| panic!("fenced line patch failed: {e}"));

    let staged_bytes = Command::new("git")
        .arg("-C")
        .arg(temp.path())
        .args(["show", ":crlf.txt"])
        .output()
        .unwrap_or_else(|e| panic!("git show failed: {e}"))
        .stdout;
    assert_eq!(
        staged_bytes, b"line1\r\nline2_new\r\nline3\r\nline4_old",
        "CRLF and missing trailing newline must be preserved byte-for-byte"
    );
    let unstaged = temp.git(&["diff"]);
    assert!(
        unstaged.contains("+line4_new"),
        "unselected line4 must remain unstaged: {unstaged}"
    );
    assert!(
        !unstaged.contains("+line2_new"),
        "staged line2 must not remain unstaged: {unstaged}"
    );
}

#[test]
fn signing_failure_and_external_staging_preserve_staged_state_without_committing() {
    let temp = E8TempRepo::new("signing");
    temp.write("a.txt", b"base\n");
    temp.git(&["add", "a.txt"]);
    temp.git(&["commit", "-m", "base"]);

    temp.write("a.txt", b"staged-v1\n");
    temp.git(&["add", "a.txt"]);
    let repo = temp.open();
    let preflight = capture_commit_preflight(&repo).unwrap_or_else(|e| panic!("preflight: {e}"));

    // External concurrent staging invalidates preflight cleanly without clobbering external index.
    temp.write("b.txt", b"external\n");
    temp.git(&["add", "b.txt"]);
    let drift_err = commit_checked(&repo, &preflight, "stale commit", false);
    assert!(drift_err.is_err(), "stale preflight must be rejected");
    assert_eq!(temp.commit_count(), 1);
    let cached = temp.git(&["diff", "--cached", "--name-only"]);
    assert!(
        cached.contains("a.txt") && cached.contains("b.txt"),
        "{cached}"
    );

    // Signing failure leaves index staged and creates zero commits.
    let fresh = capture_commit_preflight(&repo).unwrap_or_else(|e| panic!("fresh preflight: {e}"));
    temp.git(&["config", "commit.gpgsign", "true"]);
    temp.git(&["config", "gpg.program", "nonexistent-kode-gpg-binary-xyz"]);
    let sign_err =
        commit_checked_with_hooks(&repo, &fresh, "signed fail", CommitMode::Create, false);
    assert!(
        sign_err.is_err(),
        "missing signing program must fail commit"
    );
    assert_eq!(temp.commit_count(), 1);
    let still_cached = temp.git(&["diff", "--cached", "--name-only"]);
    assert!(
        still_cached.contains("a.txt") && still_cached.contains("b.txt"),
        "{still_cached}"
    );
}

#[test]
fn thousand_changed_files_status_and_folder_aggregation_sanity() {
    let temp = E8TempRepo::new("1000-files");
    temp.write("seed.txt", b"seed\n");
    temp.git(&["add", "seed.txt"]);
    temp.git(&["commit", "-m", "seed"]);

    for idx in 0..1_000_usize {
        let dir = format!("pkg_{:02}", idx / 25);
        temp.write(
            &format!("{dir}/file_{idx:04}.rs"),
            format!("pub const N: usize = {idx};\n").as_bytes(),
        );
    }

    let started = Instant::now();
    let repo = temp.open();
    let status = repo.status().unwrap_or_else(|e| panic!("status 1k: {e}"));
    let entries: Vec<ChangeTreeEntry> = build_change_entries(status.entries());
    let folders = aggregate_folder_states(&entries);
    let elapsed = started.elapsed();

    assert_eq!(entries.len(), 1_000);
    // 40 package directories plus the aggregated root key `""`.
    assert_eq!(folders.len(), 41);
    assert!(
        entries
            .iter()
            .all(|e| e.stage_state() == StageCheckState::Unstaged),
        "new files must never be auto-staged"
    );
    // Sanity bound: generous ceiling for CI/Windows Defender while catching accidental O(N^2) stalls.
    assert!(
        elapsed.as_secs() < 15,
        "1,000-file status+aggregation took unexpectedly long: {elapsed:?}"
    );
}
