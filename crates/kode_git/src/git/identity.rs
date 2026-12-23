// @author kongweiguang

//! Immutable Git identities used to bind UI hunks to exact repository state.

use crate::{DiffSnapshot, DocumentRevision, HunkId, RepositoryRevision};

use super::error::GitError;

/// Git's canonical object identifier wrapper for either supported repository object format.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GitObjectId(String);

impl GitObjectId {
    /// Returns the lowercase hexadecimal object identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Creates an identifier only after validating its format-specific hexadecimal width.
    pub(super) fn parse(value: String, format: ObjectFormat) -> Result<Self, GitError> {
        if value.len() != format.hex_len() || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(GitError::InvalidGitOutput {
                command: "object-id",
            });
        }
        Ok(Self(value.to_ascii_lowercase()))
    }
}

impl std::fmt::Display for GitObjectId {
    /// Formats the validated object identifier without adding decoration.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The Git object hash format selected by the repository.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectFormat {
    /// The standard 20-byte SHA-1 Git object identifier.
    Sha1,
    /// The 32-byte SHA-256 Git object identifier.
    Sha256,
}

impl ObjectFormat {
    /// Returns the hexadecimal width required for this repository's object IDs.
    #[must_use]
    pub const fn hex_len(self) -> usize {
        match self {
            Self::Sha1 => 40,
            Self::Sha256 => 64,
        }
    }
}

/// A validated regular-file mode from the Git index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GitFileMode(u32);

impl GitFileMode {
    /// Returns a mode from the Git index's octal representation.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Creates a mode after confirming it is a regular file mode supported by text hunks.
    pub(super) fn regular_file(mode: u32) -> Result<Self, GitError> {
        if matches!(mode, 0o100644 | 0o100755) {
            Ok(Self(mode))
        } else {
            Err(GitError::UnsupportedFileMode { mode })
        }
    }
}

/// Fingerprint of opaque Git index bytes, computed with the repository's Git object hash.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IndexFingerprint(pub(super) Option<GitObjectId>);

impl IndexFingerprint {
    /// Returns the Git hash of the index bytes, or `None` when the index does not exist yet.
    #[must_use]
    pub fn object_id(&self) -> Option<&GitObjectId> {
        self.0.as_ref()
    }
}

/// Captured concurrency identity for one target path and diff hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitSnapshotIdentity {
    pub(super) path: String,
    pub(super) repository_revision: RepositoryRevision,
    pub(super) staged_blob: Option<GitObjectId>,
    pub(super) mode: Option<GitFileMode>,
    pub(super) document_revision: DocumentRevision,
    pub(super) head_oid: Option<GitObjectId>,
    pub(super) head_blob: Option<GitObjectId>,
    pub(super) head_mode: Option<GitFileMode>,
    pub(super) index_fingerprint: IndexFingerprint,
    pub(super) state_fingerprint: GitObjectId,
    pub(super) hunk_id: HunkId,
    pub(super) object_format: ObjectFormat,
}

impl GitSnapshotIdentity {
    /// Returns the worktree-relative target path bound to the snapshot.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns the observed repository revision.
    #[must_use]
    pub const fn repository_revision(&self) -> RepositoryRevision {
        self.repository_revision
    }

    /// Returns the target's staged blob captured from the Git index.
    #[must_use]
    pub fn staged_blob(&self) -> Option<&GitObjectId> {
        self.staged_blob.as_ref()
    }

    /// Returns the target's staged regular-file mode captured from the Git index.
    #[must_use]
    pub const fn mode(&self) -> Option<GitFileMode> {
        self.mode
    }

    /// Returns the editor document revision captured with this hunk.
    #[must_use]
    pub const fn document_revision(&self) -> DocumentRevision {
        self.document_revision
    }

    /// Returns the current commit ID, or `None` for an unborn `HEAD`.
    #[must_use]
    pub fn head_oid(&self) -> Option<&GitObjectId> {
        self.head_oid.as_ref()
    }

    /// Returns the target blob in `HEAD`, or `None` when it is absent or `HEAD` is unborn.
    #[must_use]
    pub fn head_blob(&self) -> Option<&GitObjectId> {
        self.head_blob.as_ref()
    }

    /// Returns the opaque index byte fingerprint.
    #[must_use]
    pub fn index_fingerprint(&self) -> &IndexFingerprint {
        &self.index_fingerprint
    }

    /// Returns the hunk identifier bound to this identity.
    #[must_use]
    pub const fn hunk_id(&self) -> HunkId {
        self.hunk_id
    }

    /// Returns the repository's Git object format.
    #[must_use]
    pub const fn object_format(&self) -> ObjectFormat {
        self.object_format
    }

    /// Creates a hunk-specific identity from a coherent repository snapshot.
    pub(super) fn for_hunk(&self, hunk_id: HunkId) -> Self {
        let mut identity = self.clone();
        identity.hunk_id = hunk_id;
        identity
    }
}

/// A diff paired with the immutable Git state from which its hunks were computed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitDiffSnapshot {
    pub(super) snapshot: DiffSnapshot,
    pub(super) identity: GitSnapshotIdentity,
    pub(super) kind: GitDiffKind,
}

impl GitDiffSnapshot {
    /// Returns the public diff rows, hunks, and source revisions.
    #[must_use]
    pub fn snapshot(&self) -> &DiffSnapshot {
        &self.snapshot
    }

    /// Binds one existing hunk ID to the repository and document identity captured with the diff.
    pub fn identity_for_hunk(&self, hunk_id: HunkId) -> Result<GitSnapshotIdentity, GitError> {
        if self.snapshot.hunk(hunk_id).is_none() {
            return Err(GitError::MissingHunk { hunk: hunk_id });
        }
        Ok(self.identity.for_hunk(hunk_id))
    }

    /// Returns the Git hunk direction represented by this immutable snapshot.
    #[must_use]
    pub const fn kind(&self) -> GitDiffKind {
        self.kind
    }
}

/// Direction of a repository-backed diff, kept explicit so transactions cannot invert it.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitDiffKind {
    /// The worktree side differs from the current staged blob.
    Worktree,
    /// The current staged blob differs from the `HEAD` blob.
    Staged,
}
