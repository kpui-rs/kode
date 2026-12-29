// @author kongweiguang

//! Remote workflow checks: ff-only updates, fetch, push preview, exact-OID push, and redaction.

use super::super::{
    PushBranchOutcome, UpdateBranchOutcome, build_push_preview, fetch_prune, push_branch_checked,
    update_branch_ff_only,
};
use super::{TempGit, open_repo, seeded_repo};

fn clone_worktree(remote: &TempGit, label: &str, branch: &str) -> TempGit {
    let other = TempGit::new(label, false);
    other.git(&["remote", "add", "origin", &remote.path_str()]);
    other.git(&["fetch", "-q", "origin"]);
    other.git(&[
        "checkout",
        "-q",
        "-b",
        branch,
        "--track",
        &format!("origin/{branch}"),
    ]);
    other
}

#[test]
fn update_ff_only_reports_up_to_date_fast_forward_diverged_and_detached() {
    let remote = TempGit::new("update-remote", true);
    let repo = seeded_repo("update-repo");
    repo.git(&["remote", "add", "origin", &remote.path_str()]);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    let cli = open_repo(&repo.root);

    let uptodate = update_branch_ff_only(&cli)
        .unwrap_or_else(|error| panic!("up-to-date update failed: {error}"));
    assert_eq!(uptodate, UpdateBranchOutcome::AlreadyUpToDate);

    let other = clone_worktree(&remote, "update-other", "main");
    other.write("remote.txt", "remote\n");
    other.commit_all("remote commit");
    other.git(&["push", "-q", "origin", "main"]);
    let fast_forward = update_branch_ff_only(&cli)
        .unwrap_or_else(|error| panic!("fast-forward update failed: {error}"));
    match fast_forward {
        UpdateBranchOutcome::FastForwarded { to, .. } => {
            assert_eq!(to.as_str(), other.head());
        }
        unexpected => panic!("expected FastForwarded, got {unexpected:?}"),
    }
    assert_eq!(repo.read("remote.txt"), "remote\n");
    assert_eq!(repo.head(), other.head());

    repo.write("local.txt", "local\n");
    repo.commit_all("local commit");
    let local_head = repo.head();
    other.write("remote2.txt", "remote2\n");
    other.commit_all("remote commit 2");
    other.git(&["push", "-q", "origin", "main"]);
    let diverged = update_branch_ff_only(&cli)
        .unwrap_or_else(|error| panic!("diverged update failed: {error}"));
    match diverged {
        UpdateBranchOutcome::Diverged {
            ahead,
            behind,
            detail,
        } => {
            assert_eq!(
                (ahead, behind),
                (1, 1),
                "exact ahead/behind counts: {detail}"
            );
            assert!(
                detail.to_ascii_lowercase().contains("fast-forward")
                    || detail.to_ascii_lowercase().contains("diverg"),
                "useful Git detail must be retained: {detail}"
            );
        }
        unexpected => panic!("expected Diverged, got {unexpected:?}"),
    }
    assert_eq!(
        repo.head(),
        local_head,
        "diverged update must not move HEAD"
    );
    assert!(!repo.root.join(".git/MERGE_HEAD").exists());
    assert!(!repo.root.join(".git/rebase-merge").exists());
    assert!(!repo.root.join(".git/rebase-apply").exists());

    repo.git(&["switch", "-q", "-c", "local-only"]);
    let no_upstream = update_branch_ff_only(&cli)
        .unwrap_or_else(|error| panic!("no-upstream update failed: {error}"));
    assert!(
        matches!(no_upstream, UpdateBranchOutcome::NoUpstream { .. }),
        "expected NoUpstream, got {no_upstream:?}"
    );

    repo.git(&["checkout", "-q", "--detach", "HEAD"]);
    let detached = update_branch_ff_only(&cli)
        .unwrap_or_else(|error| panic!("detached update failed: {error}"));
    match detached {
        UpdateBranchOutcome::NoUpstream { detail } => {
            assert!(detail.contains("detached"), "detached detail: {detail}");
        }
        unexpected => panic!("expected NoUpstream on detached HEAD, got {unexpected:?}"),
    }
}

#[test]
fn fetch_prune_updates_remote_refs_and_redacts_credential_failures() {
    let remote = TempGit::new("fetch-remote", true);
    let repo = seeded_repo("fetch-repo");
    repo.git(&["remote", "add", "origin", &remote.path_str()]);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    let other = clone_worktree(&remote, "fetch-other", "main");
    other.write("fetched.txt", "new\n");
    other.commit_all("fetched commit");
    other.git(&["push", "-q", "origin", "main:refs/heads/feature/fetched"]);
    let cli = open_repo(&repo.root);
    let output = fetch_prune(&cli).unwrap_or_else(|error| panic!("fetch failed: {error}"));
    assert!(output.contains("feature/fetched") || !output.is_empty());
    assert_eq!(
        repo.git(&["rev-parse", "refs/remotes/origin/feature/fetched"]),
        other.head()
    );

    repo.git(&[
        "remote",
        "set-url",
        "origin",
        "https://user:s3cr3t-pass@127.0.0.1:1/repo.git",
    ]);
    let failure = fetch_prune(&cli);
    assert!(failure.is_err(), "unreachable credential URL must fail");
    let message = failure.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(
        !message.contains("s3cr3t-pass"),
        "credentials must be redacted: {message}"
    );
}

#[test]
fn push_preview_first_push_sets_upstream_and_binds_exact_oid() {
    let remote = TempGit::new("push-remote", true);
    let repo = seeded_repo("push-repo");
    repo.git(&["remote", "add", "origin", &remote.path_str()]);
    let cli = open_repo(&repo.root);

    let plan =
        build_push_preview(&cli).unwrap_or_else(|error| panic!("build preview failed: {error}"));
    assert_eq!(plan.remote(), "origin");
    assert_eq!(plan.local_branch(), "main");
    assert_eq!(plan.remote_branch(), "main");
    assert!(plan.set_upstream(), "first push must set upstream");
    assert_eq!(plan.ahead(), 1);
    assert_eq!(plan.behind(), 0);
    assert!(!plan.preview().diverged);
    assert!(!plan.preview().force_with_lease);
    assert_eq!(plan.preview().commits.len(), 1);
    assert_eq!(plan.preview().commits[0].subject, "baseline");

    let stale = push_branch_checked(&cli, &"0".repeat(40), "origin", "main", "main", true);
    assert!(stale.is_err(), "stale preview OID must be rejected");
    assert!(!remote.git_allows(&["show-ref", "--verify", "--quiet", "refs/heads/main"]));

    let pushed = push_branch_checked(
        &cli,
        plan.expected_oid().as_str(),
        plan.remote(),
        plan.local_branch(),
        plan.remote_branch(),
        true,
    )
    .unwrap_or_else(|error| panic!("push failed: {error}"));
    match pushed {
        PushBranchOutcome::Pushed {
            oid,
            upstream_configured,
            ..
        } => {
            assert_eq!(oid.as_str(), plan.expected_oid().as_str());
            assert!(upstream_configured, "first push must configure upstream");
        }
        unexpected => panic!("expected Pushed, got {unexpected:?}"),
    }
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "main@{upstream}"]),
        "origin/main"
    );
    assert_eq!(
        remote.git(&["rev-parse", "refs/heads/main"]),
        plan.expected_oid().as_str()
    );

    repo.write("second.txt", "second\n");
    repo.commit_all("second commit");
    let plan2 =
        build_push_preview(&cli).unwrap_or_else(|error| panic!("second preview failed: {error}"));
    assert!(
        !plan2.set_upstream(),
        "existing upstream must not re-run -u"
    );
    assert_eq!(plan2.ahead(), 1);
    assert_eq!(plan2.preview().commits[0].subject, "second commit");
    let pushed2 = push_branch_checked(
        &cli,
        plan2.expected_oid().as_str(),
        plan2.remote(),
        plan2.local_branch(),
        plan2.remote_branch(),
        false,
    )
    .unwrap_or_else(|error| panic!("second push failed: {error}"));
    assert!(matches!(pushed2, PushBranchOutcome::Pushed { .. }));
    assert_eq!(
        remote.git(&["rev-parse", "refs/heads/main"]),
        plan2.expected_oid().as_str()
    );
}

#[allow(
    clippy::too_many_lines,
    reason = "One end-to-end push rejection test covers diverged, hook, and auth failure paths"
)]
#[test]
fn push_rejection_never_forces_and_hook_or_auth_failures_are_reported() {
    let remote = TempGit::new("reject-remote", true);
    let repo = seeded_repo("reject-repo");
    repo.git(&["remote", "add", "origin", &remote.path_str()]);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    let other = clone_worktree(&remote, "reject-other", "main");
    other.write("remote.txt", "remote\n");
    other.commit_all("remote wins");
    other.git(&["push", "-q", "origin", "main"]);
    let remote_head = other.head();

    repo.write("local.txt", "local\n");
    repo.commit_all("local diverges");
    repo.git(&["fetch", "-q", "origin"]);
    let cli = open_repo(&repo.root);
    let plan =
        build_push_preview(&cli).unwrap_or_else(|error| panic!("diverged preview failed: {error}"));
    assert!(plan.preview().diverged);
    assert_eq!((plan.ahead(), plan.behind()), (1, 1));
    assert_eq!(plan.preview().commits.len(), 1);
    let rejected = push_branch_checked(
        &cli,
        plan.expected_oid().as_str(),
        "origin",
        "main",
        "main",
        false,
    )
    .unwrap_or_else(|error| panic!("push rejection should be structured: {error}"));
    match rejected {
        PushBranchOutcome::Rejected { reason, .. } => {
            assert!(!reason.is_empty());
            let lower = reason.to_ascii_lowercase();
            assert!(
                lower.contains("rejected")
                    || lower.contains("fetch first")
                    || lower.contains("non-fast-forward"),
                "rejection detail: {reason}"
            );
        }
        unexpected => panic!("expected Rejected without force, got {unexpected:?}"),
    }
    assert_eq!(
        remote.git(&["rev-parse", "refs/heads/main"]),
        remote_head,
        "rejected push must never rewrite the remote branch"
    );
    assert_eq!(repo.head(), plan.expected_oid().as_str());

    let hook_remote = TempGit::new("hook-remote", true);
    hook_remote.write_hook(
        "pre-receive",
        b"#!/bin/sh\necho blocked-by-hook >&2\nexit 1\n",
    );
    let hook_repo = seeded_repo("hook-repo");
    hook_repo.git(&["remote", "add", "origin", &hook_remote.path_str()]);
    hook_repo.write("hooked.txt", "hook\n");
    hook_repo.commit_all("before hook failure");
    let hook_cli = open_repo(&hook_repo.root);
    let hook_plan = build_push_preview(&hook_cli)
        .unwrap_or_else(|error| panic!("hook preview failed: {error}"));
    let hook_outcome = push_branch_checked(
        &hook_cli,
        hook_plan.expected_oid().as_str(),
        "origin",
        "main",
        "main",
        true,
    )
    .unwrap_or_else(|error| panic!("hook failure should be structured: {error}"));
    match hook_outcome {
        PushBranchOutcome::Rejected { reason, .. } | PushBranchOutcome::Failed { reason, .. } => {
            assert!(
                reason.contains("blocked-by-hook") || reason.contains("hook declined"),
                "hook stderr must be preserved: {reason}"
            );
        }
        unexpected => panic!("expected hook failure, got {unexpected:?}"),
    }
    assert!(
        !hook_remote.git_allows(&["show-ref", "--verify", "--quiet", "refs/heads/main"]),
        "failed hook push must not create the remote ref"
    );
    assert!(
        !hook_repo.git_allows(&["rev-parse", "--abbrev-ref", "main@{upstream}"]),
        "failed first push must not claim upstream"
    );

    let broken = seeded_repo("auth-repo");
    broken.git(&[
        "remote",
        "add",
        "origin",
        "https://user:s3cr3t-pass@127.0.0.1:1/repo.git",
    ]);
    let broken_cli = open_repo(&broken.root);
    let broken_plan = build_push_preview(&broken_cli)
        .unwrap_or_else(|error| panic!("offline preview failed: {error}"));
    let broken_outcome = push_branch_checked(
        &broken_cli,
        broken_plan.expected_oid().as_str(),
        "origin",
        "main",
        "main",
        true,
    )
    .unwrap_or_else(|error| panic!("offline push should be structured: {error}"));
    match broken_outcome {
        PushBranchOutcome::Failed { reason, .. } | PushBranchOutcome::Rejected { reason, .. } => {
            assert!(!reason.is_empty());
            assert!(
                !reason.contains("s3cr3t-pass"),
                "offline failure must redact credentials: {reason}"
            );
        }
        unexpected => panic!("expected offline failure, got {unexpected:?}"),
    }
}

#[test]
fn build_push_preview_reports_unborn_no_remote_detached_and_tag_name_edges() {
    let empty = TempGit::new("push-empty", false);
    let cli = open_repo(&empty.root);
    let unborn = build_push_preview(&cli);
    assert!(unborn.is_err());
    assert!(
        unborn
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
            .contains("unborn")
    );

    let no_remote = seeded_repo("push-no-remote");
    let cli = open_repo(&no_remote.root);
    let missing = build_push_preview(&cli);
    assert!(missing.is_err());
    assert!(
        missing
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
            .contains("no Git remote")
    );

    no_remote.git(&["checkout", "-q", "--detach", "HEAD"]);
    let detached = build_push_preview(&cli);
    assert!(detached.is_err());
    assert!(
        detached
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
            .contains("detached")
    );

    let tagged = seeded_repo("push-tag");
    let remote = TempGit::new("push-tag-remote", true);
    tagged.git(&["remote", "add", "origin", &remote.path_str()]);
    tagged.git(&["tag", "release"]);
    tagged.git(&["branch", "release"]);
    tagged.git(&["switch", "-q", "release"]);
    let cli = open_repo(&tagged.root);
    let plan = build_push_preview(&cli)
        .unwrap_or_else(|error| panic!("tag-shared branch preview failed: {error}"));
    assert_eq!(plan.local_branch(), "release");
    assert_eq!(plan.remote_branch(), "release");
    assert!(plan.set_upstream());
}
