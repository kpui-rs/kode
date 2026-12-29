// @author kongweiguang
#![deny(unsafe_code)]

//! In-process caches for verified `HEAD` OIDs and immutable content-addressed Git blobs.
//!
//! Eliminates repeated `git rev-parse` and `git cat-file blob` subprocess spawns during
//! hunk staging, reverting, and diff refreshes without weakening any conflict or lock guard.

use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};

use super::super::command::read_optional;
use super::super::error::GitError;
use super::super::identity::GitObjectId;
use super::GitCliRepo;

/// Maximum single blob byte size retained in the per-repo content-addressed cache.
const MAX_CACHED_BLOB_BYTES: usize = 512 * 1024;
/// Maximum number of content-addressed blobs retained in memory per `GitCliRepo`.
const MAX_CACHED_BLOBS: usize = 16;

/// Raw `.git/HEAD` bytes plus loose symbolic target ref bytes when resolvable without Git.
pub(in crate::git) type RawHeadSnapshot = (Vec<u8>, Option<Vec<u8>>);

/// Verified `HEAD` OID bound to the exact raw bytes observed on disk.
#[derive(Clone, Debug)]
pub(super) struct CachedHeadOid {
    raw: RawHeadSnapshot,
    oid: Option<GitObjectId>,
}

/// Heap-allocated optional cache bundle keeping `GitCliRepo` small inside startup event enums.
#[derive(Debug, Default)]
pub(super) struct RepoCache {
    cached_head: Option<CachedHeadOid>,
    blob_cache: BlobCache,
}

/// Bounded FIFO cache of immutable Git blob payloads keyed by cryptographic `GitObjectId`.
#[derive(Debug, Default)]
struct BlobCache {
    entries: VecDeque<(GitObjectId, Vec<u8>)>,
}

impl BlobCache {
    /// Looks up a previously verified blob payload by immutable object ID.
    pub(super) fn get(&self, oid: &GitObjectId) -> Option<Vec<u8>> {
        self.entries
            .iter()
            .find(|(key, _)| key == oid)
            .map(|(_, bytes)| bytes.clone())
    }

    /// Inserts a verified blob payload if it fits within the bounded memory budget.
    pub(super) fn insert(&mut self, oid: GitObjectId, bytes: Vec<u8>) {
        if bytes.len() > MAX_CACHED_BLOB_BYTES {
            return;
        }
        if self.entries.iter().any(|(key, _)| key == &oid) {
            return;
        }
        while self.entries.len() >= MAX_CACHED_BLOBS {
            let _ = self.entries.pop_front();
        }
        self.entries.push_back((oid, bytes));
    }
}

/// Reads raw `.git/HEAD` and its loose target ref bytes (if symbolic) for fast change detection.
pub(in crate::git) fn head_raw_snapshot(git_dir: &Path, common_dir: &Path) -> Option<RawHeadSnapshot> {
    let head_bytes = read_optional(&git_dir.join("HEAD")).ok()??;
    let target_bytes = if let Some(rest) = head_bytes.strip_prefix(b"ref: ") {
        let trimmed = rest.strip_suffix(b"\n").unwrap_or(rest);
        let rel = ref_relative_path(trimmed)?;
        let loose_git = read_optional(&git_dir.join(&rel)).ok()?;
        let loose = match loose_git {
            Some(bytes) => Some(bytes),
            None => read_optional(&common_dir.join(&rel)).ok()?,
        };
        // Only skip `rev-parse` when the loose ref file itself exists (never for packed refs).
        Some(loose?)
    } else {
        None
    };
    Some((head_bytes, target_bytes))
}

/// Converts a Git `refs/...` byte slice into a safe relative filesystem path.
pub(super) fn ref_relative_path(raw_ref: &[u8]) -> Option<PathBuf> {
    #[cfg(unix)]
    let path = {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(raw_ref))
    };
    #[cfg(not(unix))]
    let path = PathBuf::from(std::str::from_utf8(raw_ref).ok()?);
    if path.is_absolute()
        || !path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return None;
    }
    Some(path)
}

impl GitCliRepo {
    /// Resolves `HEAD` via the cached raw snapshot when unchanged, or runs full `head_oid()`.
    pub(super) fn head_oid_cached(
        &self,
        raw_before: Option<&RawHeadSnapshot>,
    ) -> Result<Option<GitObjectId>, GitError> {
        if let Some(raw) = raw_before
            && let Ok(tracker) = self.revisions.lock()
            && let Some(cache) = tracker.cache.as_deref()
            && let Some(cached) = cache.cached_head.as_ref()
            && &cached.raw == raw
        {
            return Ok(cached.oid.clone());
        }
        let oid = self.head_oid()?;
        if let Some(raw) = raw_before
            && let Some(raw_after) = self.head_raw_snapshot()
            && raw == &raw_after
            && let Ok(mut tracker) = self.revisions.lock()
        {
            let cache = tracker
                .cache
                .get_or_insert_with(|| Box::new(RepoCache::default()));
            cache.cached_head = Some(CachedHeadOid {
                raw: raw_after,
                oid: oid.clone(),
            });
        }
        Ok(oid)
    }

    /// Reads a cached immutable blob payload if previously verified in this `GitCliRepo`.
    pub(in crate::git) fn cached_blob(&self, oid: &GitObjectId) -> Option<Vec<u8>> {
        self.revisions
            .lock()
            .ok()?
            .cache
            .as_deref()?
            .blob_cache
            .get(oid)
    }

    /// Stores a verified immutable blob payload in this `GitCliRepo`'s bounded cache.
    pub(in crate::git) fn cache_blob(&self, oid: &GitObjectId, bytes: &[u8]) {
        if bytes.len() > MAX_CACHED_BLOB_BYTES {
            return;
        }
        if let Ok(mut tracker) = self.revisions.lock() {
            let cache = tracker
                .cache
                .get_or_insert_with(|| Box::new(RepoCache::default()));
            cache.blob_cache.insert(oid.clone(), bytes.to_vec());
        }
    }
}
