// @author kongweiguang

//! Commit preflight capture, optimistic verification, and post-commit drift detection.

mod reviewed;
mod verify;

use std::path::{Path, PathBuf};

use crate::git::command::{args, checked, checked_with_hooks, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId, IndexFingerprint};

#[cfg(test)]
pub(super) use self::reviewed::capture_reviewed_commit_view_with_hook;
use self::reviewed::{ReviewedCommitView, capture_reviewed_commit_view};
#[cfg(test)]
pub(super) use self::verify::reflog_count_drifted;
use self::verify::{finalize_commit_result, read_commit_parents};
use super::ChangeTreeEntry;

/// Ongoing repository multi-step operation state that constrains commits and checkouts.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RepoOpState {
    Normal,
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
    ApplyMailbox,
}

impl RepoOpState {
    /// Returns a human-readable label for UI warnings and status rows.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
            Self::Bisect => "bisect",
            Self::ApplyMailbox => "am",
        }
    }

    /// Returns `true` when no multi-step operation is active.
    #[must_use]
    pub const fn is_normal(self) -> bool {
        matches!(self, Self::Normal)
    }
}

/// Commit action selected after validating the captured repository preflight.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitMode {
    /// Creates a new commit from the reviewed index.
    Create,
    /// Replaces the current `HEAD` commit using the reviewed index.
    Amend,
}

/// Immutable snapshot captured before presenting or executing a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitPreflightSnapshot {
    worktree_dir: PathBuf,
    head_oid: Option<GitObjectId>,
    symbolic_ref: Option<String>,
    index_fingerprint: IndexFingerprint,
    reviewed_tree_oid: GitObjectId,
    repo_op_state: RepoOpState,
    staged_file_count: usize,
    reflog_count: Option<u64>,
    reflog_enabled: bool,
}

impl CommitPreflightSnapshot {
    /// Captures status entries and a bound preflight from one stable index window
    /// (retries up to 3 times on mid-capture drift).
    pub fn capture_reviewed(repo: &GitCliRepo) -> Result<(Vec<ChangeTreeEntry>, Self), GitError> {
        capture_reviewed_commit_view(repo).map(|view| {
            let (entries, _summaries, preflight) = view.into_parts();
            (entries, preflight)
        })
    }

    /// Returns the canonical worktree root bound to this preflight snapshot.
    #[must_use]
    pub fn worktree_dir(&self) -> &Path {
        &self.worktree_dir
    }

    /// Returns `HEAD` commit OID at preflight time, or `None` for an unborn branch.
    #[must_use]
    pub fn head_oid(&self) -> Option<&GitObjectId> {
        self.head_oid.as_ref()
    }

    /// Returns the symbolic `HEAD` ref (for example `refs/heads/main`), or `None` if detached.
    #[must_use]
    pub fn symbolic_ref(&self) -> Option<&str> {
        self.symbolic_ref.as_deref()
    }

    /// Returns the raw index byte fingerprint captured at preflight time.
    #[must_use]
    pub fn index_fingerprint(&self) -> &IndexFingerprint {
        &self.index_fingerprint
    }

    /// Returns the exact index tree OID captured via `git write-tree`.
    #[must_use]
    pub fn reviewed_tree_oid(&self) -> &GitObjectId {
        &self.reviewed_tree_oid
    }

    /// Returns the repository multi-step operation state at preflight time.
    #[must_use]
    pub const fn repo_op_state(&self) -> RepoOpState {
        self.repo_op_state
    }

    /// Returns the number of staged file paths observed in the snapshot.
    #[must_use]
    pub const fn staged_file_count(&self) -> usize {
        self.staged_file_count
    }

    /// Returns the pre-commit `HEAD` reflog depth, `Some(0)` for a confirmed unborn `HEAD` or
    /// zero-entry reflog, or `None` when reflog is disabled or unreadable.
    #[must_use]
    pub const fn reflog_count(&self) -> Option<u64> {
        self.reflog_count
    }

    /// Reports whether `core.logAllRefUpdates` was enabled when this preflight was captured.
    #[must_use]
    pub const fn reflog_enabled(&self) -> bool {
        self.reflog_enabled
    }

    #[cfg(test)]
    pub(super) fn set_reflog_count_for_test(&mut self, count: Option<u64>) {
        self.reflog_count = count;
    }
}

/// Outcome of a verified commit, including hook-tampering, ancestry, reflog, and message drift.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitResult {
    oid: GitObjectId,
    tree_oid: GitObjectId,
    expected_tree_oid: GitObjectId,
    tree_modified_by_hook: bool,
    symbolic_ref: Option<String>,
    expected_symbolic_ref: Option<String>,
    head_ref_drifted: bool,
    parent_drifted: bool,
    reflog_drifted: bool,
    message_drifted: bool,
    amended: bool,
    warning: Option<String>,
}

impl CommitResult {
    /// Returns the OID of the newly created (or amended) commit.
    #[must_use]
    pub fn oid(&self) -> &GitObjectId {
        &self.oid
    }

    /// Returns the tree OID recorded inside the created commit.
    #[must_use]
    pub fn tree_oid(&self) -> &GitObjectId {
        &self.tree_oid
    }

    /// Returns the preflight-reviewed index tree OID.
    #[must_use]
    pub fn expected_tree_oid(&self) -> &GitObjectId {
        &self.expected_tree_oid
    }

    /// Returns `true` when a hook or concurrent writer altered the tree actually committed.
    #[must_use]
    pub const fn tree_modified_by_hook(&self) -> bool {
        self.tree_modified_by_hook
    }

    /// Returns the symbolic `HEAD` ref observed immediately after committing.
    #[must_use]
    pub fn symbolic_ref(&self) -> Option<&str> {
        self.symbolic_ref.as_deref()
    }

    /// Returns the symbolic `HEAD` ref captured before committing.
    #[must_use]
    pub fn expected_symbolic_ref(&self) -> Option<&str> {
        self.expected_symbolic_ref.as_deref()
    }

    /// Returns `true` when symbolic `HEAD` drifted away from the pre-commit branch.
    #[must_use]
    pub const fn head_ref_drifted(&self) -> bool {
        self.head_ref_drifted
    }

    /// Returns `true` when the resulting commit's parent ancestry did not match expectations.
    #[must_use]
    pub const fn parent_drifted(&self) -> bool {
        self.parent_drifted
    }

    /// Returns `true` when `HEAD` reflog was disabled, unavailable, or did not advance by exactly 1.
    #[must_use]
    pub const fn reflog_drifted(&self) -> bool {
        self.reflog_drifted
    }

    /// Returns `true` when the recorded commit message differs from the submitted message.
    #[must_use]
    pub const fn message_drifted(&self) -> bool {
        self.message_drifted
    }

    /// Returns `true` when the commit amended the previous `HEAD`.
    #[must_use]
    pub const fn amended(&self) -> bool {
        self.amended
    }

    /// Returns a typed warning when auto-push must be paused for user review.
    #[must_use]
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// Reports whether automatic push may safely proceed without manual review.
    #[must_use]
    pub const fn auto_push_allowed(&self) -> bool {
        !self.tree_modified_by_hook
            && !self.head_ref_drifted
            && !self.parent_drifted
            && !self.reflog_drifted
            && !self.message_drifted
    }
}

/// Detects ongoing merge, rebase, cherry-pick, revert, bisect, or mailbox operations.
#[must_use]
pub fn detect_repo_op_state(repo: &GitCliRepo) -> RepoOpState {
    let git_dir = repo.git_dir();
    if git_dir.join("rebase-merge").exists() {
        return RepoOpState::Rebase;
    }
    let rebase_apply = git_dir.join("rebase-apply");
    if rebase_apply.exists() {
        if rebase_apply.join("applying").exists() {
            return RepoOpState::ApplyMailbox;
        }
        return RepoOpState::Rebase;
    }
    if git_dir.join("MERGE_HEAD").exists() {
        return RepoOpState::Merge;
    }
    if git_dir.join("CHERRY_PICK_HEAD").exists() {
        return RepoOpState::CherryPick;
    }
    if git_dir.join("REVERT_HEAD").exists() {
        return RepoOpState::Revert;
    }
    if git_dir.join("BISECT_LOG").exists() {
        return RepoOpState::Bisect;
    }
    RepoOpState::Normal
}

/// Captures the exact repository identity, index fingerprint, and reviewed tree OID before commit.
pub fn capture_commit_preflight(repo: &GitCliRepo) -> Result<CommitPreflightSnapshot, GitError> {
    capture_reviewed_commit_view(repo).map(ReviewedCommitView::into_preflight)
}

/// Commits only if repository state matches `preflight`, then verifies tree, HEAD ref, parents, reflog, and message.
pub fn commit_checked(
    repo: &GitCliRepo,
    preflight: &CommitPreflightSnapshot,
    message: &str,
    amend: bool,
) -> Result<CommitResult, GitError> {
    commit_checked_with_hooks(
        repo,
        preflight,
        message,
        if amend {
            CommitMode::Amend
        } else {
            CommitMode::Create
        },
        false,
    )
}

/// Commits after preflight validation with an explicit repository-hook policy.
///
/// Hook execution is opt-in because repository hooks are executable repository-controlled code.
pub fn commit_checked_with_hooks(
    repo: &GitCliRepo,
    preflight: &CommitPreflightSnapshot,
    message: &str,
    mode: CommitMode,
    allow_repository_hooks: bool,
) -> Result<CommitResult, GitError> {
    let amend = mode == CommitMode::Amend;
    verify_preflight(repo, preflight, message, amend)?;
    let expected_parents = if amend {
        let Some(old_head) = preflight.head_oid() else {
            return Err(commit_msg_error(
                "cannot amend an unborn branch with no commits",
            ));
        };
        read_commit_parents(repo, old_head)?
    } else {
        preflight.head_oid().cloned().into_iter().collect()
    };
    let mut command = args(&["commit", "-F", "-"]);
    if amend {
        command.push("--amend".into());
    }
    let mut input = message.as_bytes().to_vec();
    if !input.ends_with(b"\n") {
        input.push(b'\n');
    }
    checked_with_hooks(
        repo.worktree_dir(),
        &command,
        None,
        Some(&input),
        "git commit",
        allow_repository_hooks,
    )?;
    finalize_commit_result(repo, preflight, message, amend, &expected_parents)
}

/// Validates message, worktree identity, op state, HEAD, symbolic ref, index, and tree OID.
fn verify_preflight(
    repo: &GitCliRepo,
    preflight: &CommitPreflightSnapshot,
    message: &str,
    amend: bool,
) -> Result<(), GitError> {
    if message.trim().is_empty() {
        return Err(commit_msg_error("commit message cannot be empty"));
    }
    if repo.worktree_dir() != preflight.worktree_dir() {
        return Err(commit_msg_error(
            "repository worktree changed after preflight capture",
        ));
    }
    if amend && preflight.head_oid().is_none() {
        return Err(GitError::CommandFailed {
            command: "git commit --amend",
            status: None,
            stderr: "cannot amend an unborn branch with no commits".to_owned(),
        });
    }
    let current_op = detect_repo_op_state(repo);
    if current_op != preflight.repo_op_state() {
        return Err(commit_msg_error(format!(
            "repository operation state changed from {} to {}",
            preflight.repo_op_state().label(),
            current_op.label()
        )));
    }
    if repo.head_oid()? != preflight.head_oid {
        return Err(commit_msg_error(
            "HEAD changed after commit preflight; refresh and review before committing",
        ));
    }
    if read_symbolic_head(repo)? != preflight.symbolic_ref {
        return Err(commit_msg_error(
            "symbolic branch ref changed after commit preflight",
        ));
    }
    if repo.index_fingerprint()? != preflight.index_fingerprint {
        return Err(commit_msg_error(
            "Git index changed after commit preflight; refresh before committing",
        ));
    }
    if write_index_tree(repo)? != preflight.reviewed_tree_oid {
        return Err(commit_msg_error(
            "staged tree changed after commit preflight; refresh before committing",
        ));
    }
    if !amend && preflight.staged_file_count == 0 {
        return Err(commit_msg_error("no staged changes to commit"));
    }
    Ok(())
}

/// Constructs a structured preflight rejection error for `git commit`.
fn commit_msg_error(detail: impl Into<String>) -> GitError {
    GitError::CommandFailed {
        command: "git commit",
        status: None,
        stderr: detail.into(),
    }
}

/// Reads the symbolic ref of `HEAD`, returning `Ok(None)` when `HEAD` is detached.
pub(super) fn read_symbolic_head(repo: &GitCliRepo) -> Result<Option<String>, GitError> {
    let output = run(
        repo.worktree_dir(),
        &args(&["symbolic-ref", "--quiet", "HEAD"]),
        None,
        None,
        "symbolic-ref HEAD",
    )?;
    if output.status.success() {
        return single_line(&output.stdout, "symbolic-ref HEAD").map(Some);
    }
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    Err(crate::git::command::command_error(
        "symbolic-ref HEAD",
        &output,
    ))
}

/// Writes the current index tree object and returns its OID (fails on unmerged conflicts).
pub(super) fn write_index_tree(repo: &GitCliRepo) -> Result<GitObjectId, GitError> {
    let output = checked(
        repo.worktree_dir(),
        &args(&["write-tree"]),
        None,
        None,
        "git write-tree",
    )?;
    GitObjectId::parse(
        single_line(&output, "git write-tree")?,
        repo.object_format(),
    )
}

/// Formats a compact 7-character OID prefix for warning banners.
pub(crate) fn short_oid(oid: &GitObjectId) -> &str {
    oid.as_str().get(..7).unwrap_or(oid.as_str())
}
