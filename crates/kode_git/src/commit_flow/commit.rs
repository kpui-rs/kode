// @author kongweiguang

//! Commit preflight capture, optimistic verification, and hook-modified tree detection.

use std::path::{Path, PathBuf};

use crate::git::command::{args, checked, command_error, run, single_line};
use crate::git::{GitCliRepo, GitError, GitObjectId, IndexFingerprint};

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
}

impl CommitPreflightSnapshot {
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
}

/// Outcome of a verified commit, including hook-tampering and HEAD/ancestry drift detection.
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
        !self.tree_modified_by_hook && !self.head_ref_drifted && !self.parent_drifted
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
    let head_oid = repo.head_oid()?;
    let symbolic_ref = read_symbolic_head(repo)?;
    let repo_op_state = detect_repo_op_state(repo);
    let status = repo.status()?;
    let staged_file_count = super::build_change_entries(status.entries())
        .into_iter()
        .filter(super::ChangeTreeEntry::has_staged_changes)
        .count();
    // Run `git write-tree` before hashing the index because it may populate cache-tree bytes.
    let reviewed_tree_oid = write_index_tree(repo)?;
    let index_fingerprint = repo.index_fingerprint()?;
    Ok(CommitPreflightSnapshot {
        worktree_dir: repo.worktree_dir().to_path_buf(),
        head_oid,
        symbolic_ref,
        index_fingerprint,
        reviewed_tree_oid,
        repo_op_state,
        staged_file_count,
    })
}

/// Commits only if repository state matches `preflight`, then verifies tree, HEAD ref, and parents.
pub fn commit_checked(
    repo: &GitCliRepo,
    preflight: &CommitPreflightSnapshot,
    message: &str,
    amend: bool,
) -> Result<CommitResult, GitError> {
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
    checked(
        repo.worktree_dir(),
        &command,
        None,
        Some(&input),
        "git commit",
    )?;
    finalize_commit_result(repo, preflight, amend, &expected_parents)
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

/// Verifies the resulting commit's tree OID, symbolic HEAD ref, and parent ancestry.
fn finalize_commit_result(
    repo: &GitCliRepo,
    preflight: &CommitPreflightSnapshot,
    amend: bool,
    expected_parents: &[GitObjectId],
) -> Result<CommitResult, GitError> {
    let created_oid = repo.head_oid()?.ok_or(GitError::InvalidGitOutput {
        command: "rev-parse HEAD",
    })?;
    let actual_tree = read_commit_tree_oid(repo, &created_oid)?;
    let actual_symbolic_ref = read_symbolic_head(repo)?;
    let actual_parents = read_commit_parents(repo, &created_oid)?;

    let tree_modified_by_hook = actual_tree != preflight.reviewed_tree_oid;
    let head_ref_drifted = actual_symbolic_ref != preflight.symbolic_ref;
    let parent_drifted = !parents_match(
        preflight.repo_op_state(),
        amend,
        preflight.head_oid(),
        expected_parents,
        &actual_parents,
    );

    let mut reasons = Vec::new();
    if tree_modified_by_hook {
        reasons.push(format!(
            "tree ({}) differs from reviewed tree ({})",
            short_oid(&actual_tree),
            short_oid(&preflight.reviewed_tree_oid),
        ));
    }
    if head_ref_drifted {
        reasons.push(format!(
            "symbolic HEAD ({}) differs from expected ({})",
            actual_symbolic_ref.as_deref().unwrap_or("detached"),
            preflight.symbolic_ref.as_deref().unwrap_or("detached"),
        ));
    }
    if parent_drifted {
        reasons.push("parent ancestry differs from expected parent".to_owned());
    }
    let warning = (!reasons.is_empty()).then(|| {
        format!(
            "commit {} {}; auto-push paused for review",
            short_oid(&created_oid),
            reasons.join("; "),
        )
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
        amended: amend,
        warning,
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
fn read_commit_parents(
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
    Err(command_error("symbolic-ref HEAD", &output))
}

/// Writes the current index tree object and returns its OID (fails on unmerged conflicts).
fn write_index_tree(repo: &GitCliRepo) -> Result<GitObjectId, GitError> {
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

/// Formats a compact 7-character OID prefix for warning banners.
pub(crate) fn short_oid(oid: &GitObjectId) -> &str {
    oid.as_str().get(..7).unwrap_or(oid.as_str())
}
