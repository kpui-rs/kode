// @author kongweiguang

//! Branch entry/list data model shared by the Branch popup and checkout preflight.

use std::path::{Path, PathBuf};

use crate::git::GitObjectId;

/// One local or remote Git branch with live ahead/behind and worktree metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchEntry {
    pub(super) name: String,
    pub(super) full_ref: String,
    pub(super) is_remote: bool,
    pub(super) remote_name: Option<String>,
    pub(super) is_current: bool,
    pub(super) oid: Option<GitObjectId>,
    pub(super) upstream: Option<String>,
    pub(super) ahead: u64,
    pub(super) behind: u64,
    pub(super) worktree_path: Option<PathBuf>,
    pub(super) occupied_by_other_worktree: bool,
}

impl BranchEntry {
    /// Returns the short display name (for example `main` or `origin/main`).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the full Git ref name (for example `refs/heads/main`).
    #[must_use]
    pub fn full_ref(&self) -> &str {
        &self.full_ref
    }

    /// Returns `true` for remote-tracking branches under `refs/remotes/`.
    #[must_use]
    pub const fn is_remote(&self) -> bool {
        self.is_remote
    }

    /// Returns the remote name when this is a remote-tracking branch.
    #[must_use]
    pub fn remote_name(&self) -> Option<&str> {
        self.remote_name.as_deref()
    }

    /// Returns `true` when this branch is currently checked out in this worktree.
    #[must_use]
    pub const fn is_current(&self) -> bool {
        self.is_current
    }

    /// Returns the target commit OID of this branch.
    #[must_use]
    pub fn oid(&self) -> Option<&GitObjectId> {
        self.oid.as_ref()
    }

    /// Returns the configured upstream short name, if any.
    #[must_use]
    pub fn upstream(&self) -> Option<&str> {
        self.upstream.as_deref()
    }

    /// Returns ahead commit count relative to upstream.
    #[must_use]
    pub const fn ahead(&self) -> u64 {
        self.ahead
    }

    /// Returns behind commit count relative to upstream.
    #[must_use]
    pub const fn behind(&self) -> u64 {
        self.behind
    }

    /// Returns the worktree path where this branch is checked out, if any.
    #[must_use]
    pub fn worktree_path(&self) -> Option<&Path> {
        self.worktree_path.as_deref()
    }

    /// Returns `true` when another linked worktree currently holds this branch.
    #[must_use]
    pub const fn occupied_by_other_worktree(&self) -> bool {
        self.occupied_by_other_worktree
    }
}

/// Complete local and remote branch inventory for the Branch popup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchList {
    pub(super) current_branch: Option<String>,
    pub(super) detached_head_oid: Option<GitObjectId>,
    pub(super) local: Vec<BranchEntry>,
    pub(super) remote: Vec<BranchEntry>,
}

impl BranchList {
    /// Returns the active local branch name, or `None` when `HEAD` is detached or unborn.
    #[must_use]
    pub fn current_branch(&self) -> Option<&str> {
        self.current_branch.as_deref()
    }

    /// Returns the commit OID of detached `HEAD`, if currently detached.
    #[must_use]
    pub fn detached_head_oid(&self) -> Option<&GitObjectId> {
        self.detached_head_oid.as_ref()
    }

    /// Returns local branches under `refs/heads/`.
    #[must_use]
    pub fn local(&self) -> &[BranchEntry] {
        &self.local
    }

    /// Returns remote-tracking branches under `refs/remotes/` (excluding `*/HEAD`).
    #[must_use]
    pub fn remote(&self) -> &[BranchEntry] {
        &self.remote
    }
}
