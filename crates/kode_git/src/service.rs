// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    deprecated,
    reason = "Wave 1B-App still uses the deprecated repository state accessor"
)]

//! Unified async Git service facade: single-flight `StatusRead`, gen-canceled `HeavyRead`,
//! `index.lock` retry backoff, and shared 2,000-entry redacted `GitConsoleLog`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::config_audit::{GitRepoSafety, audit_repo_config};
use crate::git::RepoId;
use crate::log_graph::{DEFAULT_CONSOLE_CAPACITY, GitConsoleLog};
use crate::multi_repo::ResolvedGitDirs;
use crate::trust::{RepoTrustState, legacy_to_safety, safety_to_legacy};
use crate::watcher::{WatchActions, WatchCoalescer, WatcherHealth};

/// Retry backoff schedule (ms) when `<git_dir>/index.lock` is transiently held.
pub const INDEX_LOCK_BACKOFF_MS: [u64; 4] = [80, 160, 320, 640];
/// Age threshold (seconds) after which a lingering `index.lock` requires user confirmation.
pub const STALE_INDEX_LOCK_SECS: u64 = 60;

/// Monotonic generation ticket used to discard stale `HeavyRead` / `StatusRead` results.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Generation(pub u64);

/// Scheduling lane isolating serialized mutations, single-flight status, heavy reads, and network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitLane {
    /// Serialized index/HEAD writes (`index.lock` backoff retry).
    Write,
    /// Single-flight status/branch/folder-summary reads.
    StatusRead,
    /// Cancelable heavy reads (`log`, `diff`, `blame`).
    HeavyRead,
    /// Remote network ops (`fetch`, `pull`, `push`) with askpass bridge.
    Network,
}

/// Terminal outcome recorded for one Git command execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitCommandOutcome {
    /// Subprocess exited with status `0`.
    Ok,
    /// Subprocess exited non-zero or failed to spawn.
    Failed,
    /// Cancelled before completion due to superseded generation or user action.
    Cancelled,
    /// Killed after exceeding lane timeout budget.
    TimedOut,
}

/// Cooperative cancellation token shared across UI and worker lanes.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Single-flight scheduler state for `StatusRead` coalescing.
#[derive(Debug, Default)]
struct StatusFlightState {
    in_flight: bool,
    dirty_pending: bool,
}

/// Outcome of deciding whether to remove or prompt on `<git_dir>/index.lock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexLockCheck {
    /// Lock file does not exist.
    Absent,
    /// Lock file is recent and likely held by an active Git process.
    Active,
    /// Lock file is older than `STALE_INDEX_LOCK_SECS` and requires explicit user confirmation.
    StalePrompt {
        /// Exact lock path under `git_dir` (never `<worktree_root>/.git/index.lock`).
        lock_path: PathBuf,
        /// Observed age in seconds.
        age_secs: u64,
    },
}

/// Single shared repository service driving Commit, Diff, Git Log, Branch Pill, and Gutter.
pub struct SharedGitService {
    repo_id: RepoId,
    repo_name: String,
    dirs: ResolvedGitDirs,
    safety: Mutex<GitRepoSafety>,
    console: Mutex<GitConsoleLog>,
    watcher: Mutex<WatchCoalescer>,
    status_flight: Mutex<StatusFlightState>,
    status_gen: AtomicU64,
    heavy_gen: AtomicU64,
    active_heavy_cancel: Mutex<Option<CancelToken>>,
}

impl std::fmt::Debug for SharedGitService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SharedGitService")
            .field("repo_id", &self.repo_id)
            .field("repo_name", &self.repo_name)
            .field("dirs", &self.dirs)
            .finish_non_exhaustive()
    }
}

impl SharedGitService {
    /// Creates one shared repository service for `dirs`, auditing `<common_dir>/config`.
    #[must_use]
    pub fn new(repo_id: RepoId, dirs: ResolvedGitDirs) -> Self {
        let repo_name = dirs
            .worktree_root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("repository")
            .to_owned();
        let safety = audit_repo_config(&dirs);
        Self {
            repo_id,
            repo_name,
            dirs,
            safety: Mutex::new(safety),
            console: Mutex::new(GitConsoleLog::new(DEFAULT_CONSOLE_CAPACITY)),
            watcher: Mutex::new(WatchCoalescer::default()),
            status_flight: Mutex::new(StatusFlightState::default()),
            status_gen: AtomicU64::new(0),
            heavy_gen: AtomicU64::new(0),
            active_heavy_cancel: Mutex::new(None),
        }
    }

    /// Returns the unique repository ID.
    #[must_use]
    pub const fn repo_id(&self) -> RepoId {
        self.repo_id
    }

    /// Returns the display repository name.
    #[must_use]
    pub fn repo_name(&self) -> &str {
        &self.repo_name
    }

    /// Returns the separated `worktree_root` / `git_dir` / `common_dir` paths.
    #[must_use]
    pub const fn dirs(&self) -> &ResolvedGitDirs {
        &self.dirs
    }

    /// Returns the current operation-specific repository safety decision.
    #[must_use]
    pub fn repo_safety(&self) -> GitRepoSafety {
        self.safety
            .lock()
            .map_or(GitRepoSafety::Unreadable, |guard| guard.clone())
    }

    /// Replaces the cached safety decision after a fresh configuration audit.
    pub fn set_repo_safety(&self, next: GitRepoSafety) {
        if let Ok(mut guard) = self.safety.lock() {
            *guard = next;
        }
    }

    /// Returns the deprecated trust-shaped state for the Wave 1B-App transition.
    #[deprecated(note = "use repo_safety")]
    #[must_use]
    pub fn trust_state(&self) -> RepoTrustState {
        safety_to_legacy(self.repo_safety())
    }

    /// Updates the safety decision from a legacy trust-shaped state.
    #[deprecated(note = "use set_repo_safety")]
    pub fn set_trust_state(&self, next: RepoTrustState) {
        self.set_repo_safety(legacy_to_safety(next, &self.dirs.common_dir));
    }

    /// Enables or pauses `git_auto_refresh` watcher events and degraded fallback polls.
    pub fn set_auto_refresh(&self, enabled: bool) {
        if let Ok(mut guard) = self.watcher.lock() {
            guard.set_enabled(enabled);
        }
    }

    /// Reports whether `git_auto_refresh` is enabled.
    #[must_use]
    pub fn is_auto_refresh_enabled(&self) -> bool {
        self.watcher.lock().is_ok_and(|g| g.is_enabled())
    }

    /// Updates watcher health (`Healthy` vs `Degraded`).
    pub fn set_watcher_health(&self, health: WatcherHealth) {
        if let Ok(mut guard) = self.watcher.lock() {
            guard.set_health(health);
        }
    }

    /// Records a filesystem change notification into the coalescer.
    pub fn notify_fs_change(&self, now: Instant, affects_log: bool) {
        if let Ok(mut guard) = self.watcher.lock() {
            guard.notify_change(now, affects_log);
        }
    }

    /// Evaluates elapsed watcher debounce timers and degraded `5s` rechecks.
    #[must_use]
    pub fn poll_watcher(&self, now: Instant) -> WatchActions {
        self.watcher
            .lock()
            .map_or_else(|_| WatchActions::default(), |mut g| g.poll_due(now))
    }

    /// Attempts to claim the single-flight `StatusRead` slot; coalesces duplicate triggers.
    #[must_use]
    pub fn begin_status_read(&self) -> Option<Generation> {
        let mut flight = self.status_flight.lock().ok()?;
        if flight.in_flight {
            flight.dirty_pending = true;
            return None;
        }
        flight.in_flight = true;
        flight.dirty_pending = false;
        Some(Generation(
            self.status_gen.fetch_add(1, Ordering::AcqRel) + 1,
        ))
    }

    /// Releases the single-flight `StatusRead` slot and returns whether a coalesced rerun is due.
    #[must_use]
    pub fn finish_status_read(&self) -> bool {
        let Ok(mut flight) = self.status_flight.lock() else {
            return false;
        };
        flight.in_flight = false;
        let rerun = flight.dirty_pending;
        flight.dirty_pending = false;
        rerun
    }

    /// Cancels any active `HeavyRead` and issues a fresh generation + cancel token.
    #[must_use]
    pub fn begin_heavy_read(&self) -> (Generation, CancelToken) {
        let token = CancelToken::default();
        if let Ok(mut active) = self.active_heavy_cancel.lock()
            && let Some(prev) = active.replace(token.clone())
        {
            prev.cancel();
        }
        let ticket = Generation(self.heavy_gen.fetch_add(1, Ordering::AcqRel) + 1);
        (ticket, token)
    }

    /// Returns whether `ticket` is still the latest `HeavyRead` generation.
    #[must_use]
    pub fn is_current_heavy_gen(&self, ticket: Generation) -> bool {
        self.heavy_gen.load(Ordering::Acquire) == ticket.0
    }

    /// Appends a sanitized command audit entry attributed to `repo_name`, falling back to
    /// this service's root repo name when `repo_name` is `None` or empty.
    pub fn record_console_for_repo(
        &self,
        repo_name: Option<&str>,
        timestamp_ms: u64,
        command_label: &str,
        duration_ms: u64,
        exit_code: Option<i32>,
        raw_stderr: &str,
    ) -> u64 {
        let Ok(mut log) = self.console.lock() else {
            return 0;
        };
        let target_repo = repo_name
            .filter(|name| !name.is_empty())
            .map_or_else(|| self.repo_name.clone(), str::to_owned);
        log.record(
            timestamp_ms,
            target_repo,
            command_label,
            duration_ms,
            exit_code,
            raw_stderr,
        )
    }

    /// Appends a sanitized command audit entry to the shared 2,000-entry `GitConsoleLog`.
    pub fn record_console(
        &self,
        timestamp_ms: u64,
        command_label: &str,
        duration_ms: u64,
        exit_code: Option<i32>,
        raw_stderr: &str,
    ) -> u64 {
        self.record_console_for_repo(
            None,
            timestamp_ms,
            command_label,
            duration_ms,
            exit_code,
            raw_stderr,
        )
    }

    /// Clones a snapshot of the shared console ring buffer for `Git -> Console` / `Output -> Git`.
    #[must_use]
    pub fn console_snapshot(&self) -> GitConsoleLog {
        self.console.lock().map_or_else(
            |_| GitConsoleLog::new(DEFAULT_CONSOLE_CAPACITY),
            |g| g.clone(),
        )
    }

    /// Clears the shared console ring buffer.
    pub fn clear_console(&self) {
        if let Ok(mut log) = self.console.lock() {
            log.clear();
        }
    }

    /// Checks `<git_dir>/index.lock` age for stale-lock confirmation without deleting it.
    #[must_use]
    pub fn inspect_index_lock(&self, now: SystemTime) -> IndexLockCheck {
        inspect_index_lock_at(&self.dirs.git_dir, now)
    }
}

/// Checks `<git_dir>/index.lock` age using an explicit `git_dir` (linked-worktree safe).
#[must_use]
pub fn inspect_index_lock_at(git_dir: &Path, now: SystemTime) -> IndexLockCheck {
    let lock_path = git_dir.join("index.lock");
    let Ok(meta) = std::fs::metadata(&lock_path) else {
        return IndexLockCheck::Absent;
    };
    let age_secs = meta
        .modified()
        .ok()
        .and_then(|mtime| now.duration_since(mtime).ok())
        .map_or(0, |d| d.as_secs());
    if age_secs >= STALE_INDEX_LOCK_SECS {
        IndexLockCheck::StalePrompt {
            lock_path,
            age_secs,
        }
    } else {
        IndexLockCheck::Active
    }
}

/// Returns whether a Git stderr string indicates `<git_dir>/index.lock` contention.
#[must_use]
pub fn is_index_lock_error(stderr: &str) -> bool {
    stderr.contains("index.lock") && stderr.contains("Unable to create")
}

/// Retries a `Write` lane operation on transient `index.lock` contention with `[80, 160, 320, 640]ms` backoff.
pub fn retry_on_index_lock<T, F, S>(mut op: F, mut sleep: S) -> Result<T, String>
where
    F: FnMut() -> Result<T, String>,
    S: FnMut(Duration),
{
    let mut attempt = 0_usize;
    loop {
        match op() {
            Ok(value) => return Ok(value),
            Err(err) if is_index_lock_error(&err) && attempt < INDEX_LOCK_BACKOFF_MS.len() => {
                sleep(Duration::from_millis(INDEX_LOCK_BACKOFF_MS[attempt]));
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_console_for_repo_overrides_primary_repo_name() {
        let root = PathBuf::from("workspace/primary_repo");
        let dirs = ResolvedGitDirs {
            git_dir: root.join(".git"),
            common_dir: root.join(".git"),
            worktree_root: root,
            is_linked_worktree: false,
        };
        let service = SharedGitService::new(RepoId::new(1), dirs);
        let _ = service.record_console_for_repo(Some("secondary_repo"), 10, "git tag v1", 5, Some(0), "");
        let _ = service.record_console_for_repo(Some(""), 20, "git status", 4, Some(0), "");
        let _ = service.record_console(30, "git log", 3, Some(0), "");

        let snapshot = service.console_snapshot();
        let entries: Vec<_> = snapshot
            .entries()
            .iter()
            .map(|e| (e.repo_name.as_str(), e.command_label.as_str()))
            .collect();
        assert_eq!(
            entries,
            vec![
                ("secondary_repo", "git tag v1"),
                ("primary_repo", "git status"),
                ("primary_repo", "git log"),
            ]
        );
    }
}
