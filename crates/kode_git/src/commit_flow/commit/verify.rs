// @author kongweiguang

//! Post-commit verification for symbolic HEAD, tree OID, parents, reflog depth, and commit message.

use crate::git::command::{args, checked, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId};

use super::{CommitPreflightSnapshot, CommitResult, RepoOpState, read_symbolic_head, short_oid};

/// Reports whether `core.logAllRefUpdates` is enabled (defaults to enabled in non-bare worktrees).
pub(super) fn read_reflog_enabled(repo: &GitCliRepo) -> bool {
    let Ok(output) = run(
        repo.worktree_dir(),
        &args(&["config", "--get", "core.logAllRefUpdates"]),
        None,
        None,
        "git config core.logAllRefUpdates",
    ) else {
        return true;
    };
    if !output.status.success() {
        return true;
    }
    let value = String::from_utf8_lossy(&output.stdout);
    !matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "false" | "no" | "off" | "0"
    )
}

/// Reads `HEAD` reflog entry count without synthesizing `0` on failure.
///
/// Returns `None` when reflog recording is disabled or the count cannot be read, and `Some(0)`
/// only for a confirmed unborn `HEAD` or a successful zero count from Git.
pub(super) fn read_reflog_count(
    repo: &GitCliRepo,
    reflog_enabled: bool,
    head_oid: Option<&GitObjectId>,
) -> Option<u64> {
    if !reflog_enabled {
        return None;
    }
    if head_oid.is_none() {
        return Some(0);
    }
    read_optional_reflog_count(repo).ok().flatten()
}

/// Reads the raw `HEAD` reflog entry count, returning `Ok(None)` when no reflog is available.
fn read_optional_reflog_count(repo: &GitCliRepo) -> Result<Option<u64>, GitError> {
    let output = run(
        repo.worktree_dir(),
        &args(&["rev-list", "--walk-reflogs", "--count", "HEAD"]),
        None,
        None,
        "git rev-list --walk-reflogs --count",
    )?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = single_line(&output.stdout, "git rev-list --walk-reflogs --count")?;
    text.trim()
        .parse::<u64>()
        .map(Some)
        .map_err(|_| GitError::InvalidGitOutput {
            command: "git rev-list --walk-reflogs --count",
        })
}

/// Verifies tree OID, symbolic HEAD, parents, reflog delta, and exact submitted commit message.
pub(super) fn finalize_commit_result(
    repo: &GitCliRepo,
    preflight: &CommitPreflightSnapshot,
    submitted_message: &str,
    amend: bool,
    expected_parents: &[GitObjectId],
) -> Result<CommitResult, GitError> {
    let created_oid = repo.head_oid()?.ok_or(GitError::InvalidGitOutput {
        command: "rev-parse HEAD",
    })?;
    let actual_tree = read_commit_tree_oid(repo, &created_oid)?;
    let actual_symbolic_ref = read_symbolic_head(repo)?;
    let actual_parents = read_commit_parents(repo, &created_oid)?;
    let post_reflog_count = read_optional_reflog_count(repo).ok().flatten();
    let actual_message = read_commit_message(repo, &created_oid)?;

    let tree_modified_by_hook = actual_tree != preflight.reviewed_tree_oid;
    let head_ref_drifted = actual_symbolic_ref != preflight.symbolic_ref;
    let parent_drifted = !parents_match(
        preflight.repo_op_state(),
        amend,
        preflight.head_oid(),
        expected_parents,
        &actual_parents,
    );
    let reflog_drifted = reflog_count_drifted(
        preflight.reflog_enabled(),
        preflight.reflog_count(),
        post_reflog_count,
    );
    let message_drifted =
        normalize_commit_message(&actual_message) != normalize_commit_message(submitted_message);

    let warning = build_drift_warning(&DriftWarningInput {
        created_oid: &created_oid,
        preflight,
        actual_tree: &actual_tree,
        actual_symbolic_ref: actual_symbolic_ref.as_deref(),
        post_reflog_count,
        tree_modified_by_hook,
        head_ref_drifted,
        parent_drifted,
        reflog_drifted,
        message_drifted,
    });
    Ok(CommitResult {
        oid: created_oid,
        tree_oid: actual_tree,
        expected_tree_oid: preflight.reviewed_tree_oid.clone(),
        tree_modified_by_hook,
        symbolic_ref: actual_symbolic_ref,
        expected_symbolic_ref: preflight.symbolic_ref.clone(),
        head_ref_drifted,
        parent_drifted,
        reflog_drifted,
        message_drifted,
        amended: amend,
        warning,
    })
}

/// Checks whether the reflog depth proves exactly one commit occurred.
///
/// Reflog must be enabled and both pre-commit and post-commit counts must be readable with
/// `post_count == pre_count + 1`. Otherwise commit identity is treated as unverified so automatic
/// push pauses while the local commit remains successful.
pub(crate) fn reflog_count_drifted(
    reflog_enabled: bool,
    pre_count: Option<u64>,
    post_count: Option<u64>,
) -> bool {
    if !reflog_enabled {
        return true;
    }
    let (Some(pre_count), Some(post_count)) = (pre_count, post_count) else {
        return true;
    };
    Some(post_count) != pre_count.checked_add(1)
}

/// Borrowed post-commit facts used to format one consolidated drift warning message.
struct DriftWarningInput<'a> {
    created_oid: &'a GitObjectId,
    preflight: &'a CommitPreflightSnapshot,
    actual_tree: &'a GitObjectId,
    actual_symbolic_ref: Option<&'a str>,
    post_reflog_count: Option<u64>,
    tree_modified_by_hook: bool,
    head_ref_drifted: bool,
    parent_drifted: bool,
    reflog_drifted: bool,
    message_drifted: bool,
}

/// Assembles a concise user-facing warning naming every post-commit invariant that drifted.
fn build_drift_warning(input: &DriftWarningInput<'_>) -> Option<String> {
    let mut reasons = Vec::new();
    if input.tree_modified_by_hook {
        reasons.push(format!(
            "tree ({}) differs from reviewed tree ({})",
            short_oid(input.actual_tree),
            short_oid(&input.preflight.reviewed_tree_oid),
        ));
    }
    if input.head_ref_drifted {
        reasons.push(format!(
            "symbolic HEAD ({}) differs from expected ({})",
            input.actual_symbolic_ref.unwrap_or("detached"),
            input
                .preflight
                .symbolic_ref
                .as_deref()
                .unwrap_or("detached"),
        ));
    }
    if input.parent_drifted {
        reasons.push("parent ancestry differs from expected parent".to_owned());
    }
    if input.reflog_drifted {
        if !input.preflight.reflog_enabled() {
            reasons.push(
                "HEAD reflog recording is disabled or unavailable; commit identity could not be verified"
                    .to_owned(),
            );
        } else if let (Some(pre_count), Some(post_count)) =
            (input.preflight.reflog_count(), input.post_reflog_count)
        {
            reasons.push(format!(
                "HEAD reflog depth ({post_count}) did not increment by exactly 1 from {pre_count}",
            ));
        } else {
            reasons.push(
                "HEAD reflog recording is disabled or unavailable; commit identity could not be verified"
                    .to_owned(),
            );
        }
    }
    if input.message_drifted {
        reasons.push("commit message differs from submitted message".to_owned());
    }
    (!reasons.is_empty()).then(|| {
        format!(
            "commit {} {}; auto-push paused for review",
            short_oid(input.created_oid),
            reasons.join("; "),
        )
    })
}

/// Checks whether the resulting commit's parents match the pre-commit expectation.
fn parents_match(
    op_state: RepoOpState,
    amend: bool,
    preflight_head: Option<&GitObjectId>,
    expected_parents: &[GitObjectId],
    actual_parents: &[GitObjectId],
) -> bool {
    if amend || op_state == RepoOpState::Normal {
        actual_parents == expected_parents
    } else {
        actual_parents.first() == preflight_head
    }
}

/// Reads the ordered parent commit OIDs of a specific commit via `git rev-list --parents`.
pub(super) fn read_commit_parents(
    repo: &GitCliRepo,
    commit_oid: &GitObjectId,
) -> Result<Vec<GitObjectId>, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["rev-list", "--parents", "-n", "1", commit_oid.as_str()]),
        None,
        None,
        "git rev-list --parents",
    )?;
    let line = single_line(&output, "git rev-list --parents")?;
    let mut parts = line.split_whitespace();
    let Some(first) = parts.next() else {
        return Err(GitError::InvalidGitOutput {
            command: "git rev-list --parents",
        });
    };
    if first != commit_oid.as_str() {
        return Err(GitError::InvalidGitOutput {
            command: "git rev-list --parents",
        });
    }
    parts
        .map(|raw| GitObjectId::parse(raw.to_owned(), repo.object_format()))
        .collect()
}

/// Reads the tree object OID recorded by a specific commit.
fn read_commit_tree_oid(
    repo: &GitCliRepo,
    commit_oid: &GitObjectId,
) -> Result<GitObjectId, GitError> {
    let spec = format!("{}^{{tree}}", commit_oid.as_str());
    let output = checked(
        repo.worktree_dir(),
        &args(&["rev-parse", "--verify", &spec]),
        None,
        None,
        "rev-parse commit tree",
    )?;
    GitObjectId::parse(
        single_line(&output, "rev-parse commit tree")?,
        repo.object_format(),
    )
}

/// Reads the raw commit message body (`%B`) recorded by `commit_oid`.
fn read_commit_message(repo: &GitCliRepo, commit_oid: &GitObjectId) -> Result<String, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["log", "-1", "--format=%B", commit_oid.as_str()]),
        None,
        None,
        "git log --format=%B",
    )?;
    String::from_utf8(output).map_err(|_| GitError::InvalidGitOutput {
        command: "git log --format=%B",
    })
}

/// Normalizes CRLF and trailing whitespace so platform newlines match Git's stored message.
fn normalize_commit_message(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}
