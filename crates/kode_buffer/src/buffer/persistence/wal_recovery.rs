// @author kongweiguang
#![deny(unsafe_code)]

//! Debounce gating and startup inspection helpers for CRC32-framed WAL crash recovery.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::DocumentId;

/// Default WAL flush debounce interval (`250ms`).
pub const WAL_DEBOUNCE_MS: u64 = 250;

/// Tracks pending edits and gates asynchronous WAL flushes to `debounce` intervals.
#[derive(Clone, Debug)]
pub struct WalDebounceGate {
    debounce: Duration,
    first_dirty_at: Option<Instant>,
}

impl WalDebounceGate {
    /// Creates a gate using the supplied debounce interval.
    #[must_use]
    pub const fn new(debounce: Duration) -> Self {
        Self {
            debounce,
            first_dirty_at: None,
        }
    }

    /// Creates a gate using the standard `WAL_DEBOUNCE_MS` (`250ms`) window.
    #[must_use]
    pub const fn standard() -> Self {
        Self::new(Duration::from_millis(WAL_DEBOUNCE_MS))
    }

    /// Records that a document mutation arrived at `now`.
    pub fn mark_dirty(&mut self, now: Instant) {
        if self.first_dirty_at.is_none() {
            self.first_dirty_at = Some(now);
        }
    }

    /// Returns whether pending edits have aged at least `debounce` and should flush now.
    #[must_use]
    pub fn should_flush(&self, now: Instant) -> bool {
        self.first_dirty_at
            .is_some_and(|started| now.saturating_duration_since(started) >= self.debounce)
    }

    /// Clears the pending timer after a durable WAL flush completes.
    pub fn mark_flushed(&mut self) {
        self.first_dirty_at = None;
    }

    /// Returns whether edits are still waiting for a debounced WAL flush.
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.first_dirty_at.is_some()
    }
}

impl Default for WalDebounceGate {
    fn default() -> Self {
        Self::standard()
    }
}

/// Summary returned by startup recovery scanning for a single document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalRecoverySummary {
    /// Per-document recovery directory inspected.
    pub directory: PathBuf,
    /// `true` when at least one uncleaned manifest or WAL generation exists.
    pub has_unclean_wal: bool,
    /// Number of `.wal` generation files discovered for this document.
    pub wal_file_count: usize,
    /// Number of `.manifest` files discovered for this document.
    pub manifest_count: usize,
    /// Total bytes occupied by discovered WAL/manifest artifacts.
    pub total_bytes: u64,
}

/// Scans `root` for uncleaned crash-recovery artifacts belonging to `target` without mutating them.
pub fn inspect_recovery_dir(
    root: &Path,
    target: &Path,
    id: DocumentId,
) -> io::Result<WalRecoverySummary> {
    let paths = super::manifest::RecoveryPaths::with_root(root, target, id)?;
    let dir = paths.directory().to_path_buf();
    let mut wal_file_count = 0_usize;
    let mut manifest_count = 0_usize;
    let mut total_bytes = 0_u64;
    if dir.exists() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if !meta.is_file() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.ends_with(".wal") {
                wal_file_count += 1;
                total_bytes = total_bytes.saturating_add(meta.len());
            } else if name.ends_with(".manifest") {
                manifest_count += 1;
                total_bytes = total_bytes.saturating_add(meta.len());
            }
        }
    }
    let has_unclean_wal = wal_file_count > 0 || manifest_count > 0;
    Ok(WalRecoverySummary {
        directory: dir,
        has_unclean_wal,
        wal_file_count,
        manifest_count,
        total_bytes,
    })
}

/// Deletes all WAL/manifest/lock artifacts for `target` inside `root` after explicit discard.
pub fn discard_recovery_dir(root: &Path, target: &Path, id: DocumentId) -> io::Result<()> {
    let paths = super::manifest::RecoveryPaths::with_root(root, target, id)?;
    let dir = paths.directory();
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}
