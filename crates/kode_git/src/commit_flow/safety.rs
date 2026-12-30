// @author kongweiguang
#![deny(unsafe_code)]

//! Monotonic async snapshot gating and pre-mutation HEAD/index/disk staleness checks.

mod ops;

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::git::{GitCliRepo, GitError, GitObjectId, IndexFingerprint};

pub use self::ops::{
    ActiveGitOp, abort_active_op, continue_active_op, detect_active_git_op,
    mark_conflict_resolved, parse_porcelain_v2_unmerged, skip_active_op,
};

/// Computes a deterministic 64-bit FNV-1a identifier for a repository root path.
///
/// Paths are normalized to forward slashes with trailing separators stripped and ASCII
/// lowercased on Windows so equivalent spellings share one gating identity.
#[must_use]
pub fn repo_root_hash(root: &Path) -> u64 {
    let mut normalized = root.to_string_lossy().replace('\\', "/");
    while normalized.len() > 1 && normalized.ends_with('/') {
        let _ = normalized.pop();
    }
    if cfg!(windows) {
        normalized = normalized.to_ascii_lowercase();
    }
    fnv1a_bytes(normalized.as_bytes())
}

/// Monotonic `(repo_id, generation)` stamp carried by every async Git refresh request/result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SnapshotStamp {
    repo_id: u64,
    generation: u64,
}

impl SnapshotStamp {
    /// Constructs a stamp from a repository root hash and monotonic generation.
    #[must_use]
    pub const fn new(repo_id: u64, generation: u64) -> Self {
        Self {
            repo_id,
            generation,
        }
    }

    /// Returns the normalized repository identity hash.
    #[must_use]
    pub const fn repo_id(self) -> u64 {
        self.repo_id
    }

    /// Returns the strictly monotonic generation number.
    #[must_use]
    pub const fn generation(self) -> u64 {
        self.generation
    }
}

/// Gate rejecting stale or cross-repository async Git results arriving out of order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotGate {
    active_repo_id: u64,
    latest_generation: u64,
    applied_stamp: Option<SnapshotStamp>,
}

impl SnapshotGate {
    /// Creates a new gate bound to `initial_root` at generation `0`.
    #[must_use]
    pub fn for_repo(initial_root: &Path) -> Self {
        Self {
            active_repo_id: repo_root_hash(initial_root),
            latest_generation: 0,
            applied_stamp: None,
        }
    }

    /// Retargets the gate when the active repository switches, fencing prior in-flight work.
    pub fn set_active_repo(&mut self, root: &Path) -> u64 {
        let next_id = repo_root_hash(root);
        if next_id != self.active_repo_id {
            self.active_repo_id = next_id;
            self.latest_generation = self.latest_generation.saturating_add(1);
            self.applied_stamp = None;
        }
        next_id
    }

    /// Issues the next monotonic `(repo_id, generation)` stamp for `repo_root`.
    pub fn issue(&mut self, repo_root: &Path) -> SnapshotStamp {
        let repo_id = repo_root_hash(repo_root);
        if repo_id != self.active_repo_id {
            self.active_repo_id = repo_id;
            self.applied_stamp = None;
        }
        self.latest_generation = self.latest_generation.saturating_add(1);
        SnapshotStamp::new(self.active_repo_id, self.latest_generation)
    }

    /// Returns whether `stamp` matches the active repository and latest issued generation.
    #[must_use]
    pub const fn is_current(&self, stamp: SnapshotStamp) -> bool {
        stamp.repo_id == self.active_repo_id && stamp.generation == self.latest_generation
    }

    /// Accepts `stamp` only if it matches the latest issued `(repo_id, generation)`.
    pub fn accept(&mut self, stamp: SnapshotStamp) -> bool {
        if !self.is_current(stamp) {
            return false;
        }
        self.applied_stamp = Some(stamp);
        true
    }

    /// Returns the most recently accepted stamp, if any.
    #[must_use]
    pub const fn applied_stamp(&self) -> Option<SnapshotStamp> {
        self.applied_stamp
    }

    /// Returns the currently active repository identity hash.
    #[must_use]
    pub const fn active_repo_id(&self) -> u64 {
        self.active_repo_id
    }

    /// Returns the latest issued generation number.
    #[must_use]
    pub const fn latest_generation(&self) -> u64 {
        self.latest_generation
    }
}

/// Structured mismatch returned by pre-mutation `HEAD`, index, or disk-file staleness guards.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StalenessError {
    /// External Git moved `HEAD` after the snapshot was captured.
    HeadMoved {
        expected: Option<String>,
        actual: Option<String>,
    },
    /// External Git modified `.git/index` after the snapshot was captured.
    IndexChanged,
    /// Target file on disk changed externally before saving a merge resolution.
    FileChangedOnDisk { path: PathBuf },
}

impl fmt::Display for StalenessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HeadMoved { expected, actual } => write!(
                f,
                "HEAD changed concurrently (expected {}, found {}); refresh before retrying",
                expected.as_deref().unwrap_or("unborn"),
                actual.as_deref().unwrap_or("unborn")
            ),
            Self::IndexChanged => {
                f.write_str("Git index changed concurrently; refresh before retrying")
            }
            Self::FileChangedOnDisk { path } => write!(
                f,
                "file changed on disk externally before saving resolution: {}",
                path.display()
            ),
        }
    }
}

impl core::error::Error for StalenessError {}

/// On-disk byte-hash and metadata stamp used to guard merge-resolution writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileContentStamp {
    len: u64,
    modified_nanos: Option<u128>,
    content_hash: u64,
}

impl FileContentStamp {
    /// Captures size, mtime, and FNV-1a 64-bit hash of `path`.
    pub fn capture(path: &Path) -> Result<Self, GitError> {
        let meta = std::fs::metadata(path).map_err(|err| GitError::Io {
            operation: "stat file for staleness check",
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        let bytes = std::fs::read(path).map_err(|err| GitError::Io {
            operation: "read file for staleness check",
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        let modified_nanos = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos());
        Ok(Self {
            len: meta.len(),
            modified_nanos,
            content_hash: fnv1a_bytes(&bytes),
        })
    }

    /// Returns the captured byte length.
    #[must_use]
    pub const fn len(self) -> u64 {
        self.len
    }

    /// Returns whether the captured file was empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }

    /// Returns the captured FNV-1a 64-bit content hash.
    #[must_use]
    pub const fn content_hash(self) -> u64 {
        self.content_hash
    }

    /// Verifies that `path` on disk still matches this stamp.
    pub fn verify_matches(self, path: &Path) -> Result<(), StalenessError> {
        let Ok(current) = Self::capture(path) else {
            return Err(StalenessError::FileChangedOnDisk {
                path: path.to_path_buf(),
            });
        };
        if current != self {
            return Err(StalenessError::FileChangedOnDisk {
                path: path.to_path_buf(),
            });
        }
        Ok(())
    }
}

/// Captured `HEAD` OID and index fingerprint verified before index/worktree mutations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoMutationGuard {
    head_oid: Option<GitObjectId>,
    index_fingerprint: IndexFingerprint,
}

impl RepoMutationGuard {
    /// Constructs a guard directly from a previously captured `HEAD` OID and index fingerprint.
    #[must_use]
    pub const fn from_parts(
        head_oid: Option<GitObjectId>,
        index_fingerprint: IndexFingerprint,
    ) -> Self {
        Self {
            head_oid,
            index_fingerprint,
        }
    }

    /// Captures the live `HEAD` OID and raw index fingerprint from `repo`.
    pub fn capture(repo: &GitCliRepo) -> Result<Self, GitError> {
        Ok(Self {
            head_oid: repo.head_oid()?,
            index_fingerprint: repo.index_fingerprint()?,
        })
    }

    /// Rejects the mutation only when external Git moved `HEAD`.
    ///
    /// Appropriate for worktree-only discards where `.git/index` stat-cache updates from a prior
    /// restore do not conflict with the operation, while a concurrent `HEAD` move must abort.
    pub fn verify_head_against(
        &self,
        repo: &GitCliRepo,
    ) -> Result<(), Result<StalenessError, GitError>> {
        let actual_head = match repo.head_oid() {
            Ok(oid) => oid,
            Err(err) => return Err(Err(err)),
        };
        if actual_head != self.head_oid {
            return Err(Ok(StalenessError::HeadMoved {
                expected: self.head_oid.as_ref().map(|o| o.as_str().to_owned()),
                actual: actual_head.as_ref().map(|o| o.as_str().to_owned()),
            }));
        }
        Ok(())
    }

    /// Rejects the mutation when external Git moved `HEAD` or altered `.git/index`.
    pub fn verify_against(
        &self,
        repo: &GitCliRepo,
    ) -> Result<(), Result<StalenessError, GitError>> {
        self.verify_head_against(repo)?;
        let actual_index = match repo.index_fingerprint() {
            Ok(fp) => fp,
            Err(err) => return Err(Err(err)),
        };
        if actual_index != self.index_fingerprint {
            return Err(Ok(StalenessError::IndexChanged));
        }
        Ok(())
    }
}

fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3_u64);
    }
    hash
}
