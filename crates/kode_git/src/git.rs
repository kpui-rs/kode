// @author kongweiguang

//! Real Git CLI access and conditional hunk publication through the worktree index lock.

mod command;
mod error;
mod identity;
mod index;
mod publish;
mod repo;
mod snapshot;
mod transaction;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_support;

pub use error::GitError;
pub use identity::{
    GitDiffKind, GitDiffSnapshot, GitFileMode, GitObjectId, GitSnapshotIdentity, IndexFingerprint,
    ObjectFormat,
};
pub use repo::GitCliRepo;
pub use transaction::{GitCommitOutcome, StageHunkTransaction, UnstageHunkTransaction};
