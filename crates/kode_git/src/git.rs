// @author kongweiguang

//! Real Git CLI access, multi-repo topology, porcelain v2 status, and locked index publication.

pub(crate) mod command;
mod error;
mod identity;
mod index;
pub mod isolation;
mod publish;
mod registry;
mod repo;
mod snapshot;
mod status;
mod transaction;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_g1;
#[cfg(test)]
mod tests_g1_rework;
#[cfg(test)]
mod tests_recovery;
#[cfg(test)]
pub(crate) mod tests_support;

pub use command::{
    GIT_COMMIT_TIMEOUT, GIT_OPERATION_TIMEOUT, GIT_SHOW_TIMEOUT, GIT_STATUS_TIMEOUT,
    timeout_for_command,
};
pub use error::GitError;
pub use identity::{
    GitDiffKind, GitDiffSnapshot, GitFileMode, GitObjectId, GitSnapshotIdentity, IndexFingerprint,
    ObjectFormat,
};
pub use registry::{RepoId, RepoInfo, RepoLocation, RepoRegistry};
pub use repo::GitCliRepo;
pub use status::{
    GitBranchInfo, GitChangeEntry, GitConflictEntry, GitHeadState, GitStatusCode, GitStatusEntry,
    GitStatusSnapshot, GitSubmoduleState, IgnoredEntries,
};
pub use transaction::{GitCommitOutcome, StageHunkTransaction, UnstageHunkTransaction};
