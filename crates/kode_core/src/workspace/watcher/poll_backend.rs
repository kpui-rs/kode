// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-dependency symlink-safe polling `FsWatchBackend` feeding `WorkspaceWatcher`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::{FsChangeEvent, FsWatchBackend, WatchPoll, should_ignore_watch_path};

/// Default minimum cooldown between full rescans after an overflow (`winc-watch` parity).
pub const RESCAN_INTERVAL: Duration = Duration::from_secs(5);

/// Maximum tracked entries before escalating to `WatchPoll::Overflow` without busy-spinning.
pub const MAX_WATCH_ENTRIES: usize = 10_000;

/// Metadata fingerprint capturing size and modification timestamp without reading file bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EntryStamp {
    size: u64,
    modified: Option<SystemTime>,
    is_dir: bool,
}

/// Pure-Rust filesystem watcher backend avoiding symlink loops and external crate deps.
///
/// Reuses `WorkspaceWatcher` coalescing (`350ms` quiet / `1200ms` max defer) while bounding
/// traversal work with `max_entries` and `rescan_interval`.
#[derive(Debug)]
pub struct PollingFsWatchBackend {
    root: PathBuf,
    poll_interval: Duration,
    rescan_interval: Duration,
    max_entries: usize,
    snapshot: Option<BTreeMap<String, EntryStamp>>,
    last_scan: Option<Instant>,
    overflow_until: Option<Instant>,
}

impl PollingFsWatchBackend {
    /// Creates a backend watching `root` with production caps (`10,000` entries, `5s` rescan).
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            // Idle cadence: with `.git` internals skipped a full scan is cheap, so 500ms avoids
            // redundant stats while keeping external-edit and branch/index detection within 1s
            // (500ms poll + 350ms coalesce window < 1000ms).
            poll_interval: Duration::from_millis(500),
            rescan_interval: RESCAN_INTERVAL,
            max_entries: MAX_WATCH_ENTRIES,
            snapshot: None,
            last_scan: None,
            overflow_until: None,
        }
    }

    /// Overrides the directory scan cadence (clamped to avoid spin loops).
    #[must_use]
    pub fn with_poll_interval(mut self, interval: Duration) -> Self {
        self.poll_interval = interval.max(Duration::from_millis(25));
        self
    }

    /// Overrides the minimum cooldown between full rescans after overflow.
    #[must_use]
    pub fn with_rescan_interval(mut self, interval: Duration) -> Self {
        self.rescan_interval = interval;
        self
    }

    /// Overrides the tracked entry limit (clamped to at least 1 so overflow stays representable).
    #[must_use]
    pub fn with_max_entries(mut self, max_entries: usize) -> Self {
        self.max_entries = max_entries.max(1);
        self
    }

    /// Runs a single scan cycle relative to `now` (exposed for deterministic unit tests).
    fn scan_at(&mut self, now: Instant) -> Result<WatchPoll, String> {
        if let Some(until) = self.overflow_until
            && now < until
        {
            return Ok(WatchPoll::Idle);
        }
        let Some(next) = scan_tree(&self.root, self.max_entries)? else {
            self.snapshot = None;
            self.last_scan = Some(now);
            self.overflow_until = Some(now + self.rescan_interval);
            return Ok(WatchPoll::Overflow);
        };
        self.overflow_until = None;
        self.last_scan = Some(now);
        let Some(previous) = self.snapshot.replace(next) else {
            return Ok(WatchPoll::Idle);
        };
        let current = self.snapshot.as_ref().unwrap_or(&previous);
        let events = diff_snapshots(&previous, current);
        if events.is_empty() {
            Ok(WatchPoll::Idle)
        } else {
            Ok(WatchPoll::Events(events))
        }
    }
}

impl FsWatchBackend for PollingFsWatchBackend {
    fn poll_events(&mut self, timeout: Duration) -> Result<WatchPoll, String> {
        let now = Instant::now();
        let due = self
            .last_scan
            .is_none_or(|last| now.saturating_duration_since(last) >= self.poll_interval);
        if !due {
            let sleep_for = self
                .last_scan
                .and_then(|last| {
                    self.poll_interval
                        .checked_sub(now.saturating_duration_since(last))
                })
                .unwrap_or(timeout)
                .min(timeout);
            if !sleep_for.is_zero() {
                std::thread::sleep(sleep_for);
            }
            return Ok(WatchPoll::Idle);
        }
        self.scan_at(now)
    }
}

/// Returns whether `rel` is one of the cheap Git control paths worth shallow scanning.
///
/// Only the small files that flip on branch switches / index changes are tracked. Heavy
/// metadata trees (`objects`, `hooks`, `logs`, `info`, `modules`, `worktrees`, ...) are never
/// walked so an idle poll stays proportional to the number of real workspace files instead of
/// the entire object database (the historical `1,312ms / 10s` idle-CPU root cause).
fn is_git_control_tracked(rel: &str) -> bool {
    matches!(
        rel,
        ".git/HEAD" | ".git/index" | ".git/packed-refs" | ".git/refs" | ".git/refs/heads"
    ) || rel.starts_with(".git/refs/heads/")
}

/// Returns whether a `.git` subtree directory is cheap enough to descend into.
///
/// We only descend into `.git` itself (to reach `HEAD`/`index`/`packed-refs`) and the branch
/// ref directories. Every other `.git` subtree is treated as opaque heavy metadata.
fn git_dir_descend_allowed(rel: &str) -> bool {
    matches!(rel, ".git" | ".git/refs" | ".git/refs/heads")
}

/// Walks `root` iteratively without following symlinks, returning `None` when `max_entries` trips.
///
/// `.git` is handled specially: only the cheap control files (`HEAD`, `index`, `packed-refs`,
/// `refs/heads`) are fingerprinted, so branch/index switches are still caught within one poll
/// cycle while the huge object/hook/log trees are skipped entirely.
fn scan_tree(
    root: &Path,
    max_entries: usize,
) -> Result<Option<BTreeMap<String, EntryStamp>>, String> {
    if !root.exists() {
        return Err(format!("watch root does not exist: {}", root.display()));
    }
    let mut entries = BTreeMap::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel_prefix)) = stack.pop() {
        let read_dir = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => continue,
        };
        for item in read_dir.flatten() {
            let path = item.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let file_type = meta.file_type();
            // Never follow symlinks so directory cycles cannot hang or blow watch quotas.
            if file_type.is_symlink() {
                continue;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            let rel = if rel_prefix.is_empty() {
                name
            } else {
                format!("{rel_prefix}/{name}")
            };
            if should_ignore_watch_path(&rel) {
                continue;
            }
            let in_git = rel == ".git" || rel.starts_with(".git/");
            if in_git && rel != ".git" && !is_git_control_tracked(&rel) {
                // Skip heavy `.git` internals (objects/hooks/logs/info/modules/worktrees/...).
                continue;
            }
            if entries.len() >= max_entries {
                return Ok(None);
            }
            let is_dir = file_type.is_dir();
            entries.insert(
                rel.clone(),
                EntryStamp {
                    size: if is_dir { 0 } else { meta.len() },
                    modified: meta.modified().ok(),
                    is_dir,
                },
            );
            if is_dir {
                let descend = if in_git {
                    git_dir_descend_allowed(&rel)
                } else {
                    true
                };
                if descend {
                    stack.push((path, rel));
                }
            }
        }
    }
    Ok(Some(entries))
}

/// Computes deterministic `Created` / `Modified` / `Removed` events between two snapshots.
fn diff_snapshots(
    previous: &BTreeMap<String, EntryStamp>,
    current: &BTreeMap<String, EntryStamp>,
) -> Vec<FsChangeEvent> {
    let mut events = Vec::new();
    for (path, stamp) in current {
        match previous.get(path) {
            None => events.push(FsChangeEvent::Created(path.clone())),
            Some(old) if old != stamp && !stamp.is_dir => {
                events.push(FsChangeEvent::Modified(path.clone()));
            }
            _ => {}
        }
    }
    for path in previous.keys() {
        if !current.contains_key(path) {
            events.push(FsChangeEvent::Removed(path.clone()));
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{OverflowReason, WatchBatchOutcome, WorkspaceWatcher};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "kode-feat4-watch-{tag}-{}-{nanos}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            let _ = fs::create_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn detects_create_modify_remove_and_ignores_noisy_build_dirs() {
        let tmp = TempDir::new("diff");
        let _ = fs::create_dir_all(tmp.0.join("src"));
        let _ = fs::create_dir_all(tmp.0.join("target/debug"));
        let _ = fs::create_dir_all(tmp.0.join("node_modules/pkg"));
        let _ = fs::create_dir_all(tmp.0.join(".git/objects/ab"));
        let _ = fs::write(tmp.0.join("src/a.rs"), "fn a() {}\n");

        let mut backend = PollingFsWatchBackend::new(tmp.0.clone());
        let t0 = Instant::now();
        assert_eq!(backend.scan_at(t0), Ok(WatchPoll::Idle));

        let _ = fs::write(tmp.0.join("src/b.rs"), "fn b() {}\n");
        let _ = fs::write(tmp.0.join("src/a.rs"), "fn a() { let _ = 1; }\n");
        let _ = fs::write(tmp.0.join("target/debug/kode.exe"), "bin");
        let _ = fs::write(tmp.0.join("node_modules/pkg/index.js"), "js");
        let _ = fs::write(tmp.0.join(".git/objects/ab/1234"), "obj");
        let events = match backend.scan_at(t0 + Duration::from_secs(1)) {
            Ok(WatchPoll::Events(ev)) => ev,
            other => panic!("expected incremental events, got {other:?}"),
        };
        assert!(events.contains(&FsChangeEvent::Created("src/b.rs".to_owned())));
        assert!(events.contains(&FsChangeEvent::Modified("src/a.rs".to_owned())));
        assert!(!events.iter().any(|e| format!("{e:?}").contains("target")));
        assert!(
            !events
                .iter()
                .any(|e| format!("{e:?}").contains("node_modules"))
        );
        assert!(
            !events
                .iter()
                .any(|e| format!("{e:?}").contains(".git/objects"))
        );

        let _ = fs::remove_file(tmp.0.join("src/b.rs"));
        let removed = backend.scan_at(t0 + Duration::from_secs(2));
        assert_eq!(
            removed,
            Ok(WatchPoll::Events(vec![FsChangeEvent::Removed(
                "src/b.rs".to_owned()
            )]))
        );
    }

    #[test]
    fn skips_git_heavy_internals_but_tracks_head_and_worktree_edits() {
        let tmp = TempDir::new("git-skip");
        let _ = fs::create_dir_all(tmp.0.join("src"));
        let _ = fs::create_dir_all(tmp.0.join(".git/objects/ab"));
        let _ = fs::create_dir_all(tmp.0.join(".git/hooks"));
        let _ = fs::create_dir_all(tmp.0.join(".git/logs/refs/heads"));
        let _ = fs::create_dir_all(tmp.0.join(".git/refs/heads"));
        let _ = fs::write(tmp.0.join("src/a.rs"), "fn a() {}\n");
        let _ = fs::write(tmp.0.join(".git/HEAD"), "ref: refs/heads/main\n");

        let mut backend = PollingFsWatchBackend::new(tmp.0.clone());
        let t0 = Instant::now();
        assert_eq!(backend.scan_at(t0), Ok(WatchPoll::Idle));

        // The baseline snapshot must exclude the heavy `.git` trees entirely.
        let snapshot = backend.snapshot.as_ref().expect("baseline snapshot");
        assert!(!snapshot.keys().any(|k| k.starts_with(".git/objects")));
        assert!(!snapshot.keys().any(|k| k.starts_with(".git/hooks")));
        assert!(!snapshot.keys().any(|k| k.starts_with(".git/logs")));
        assert!(snapshot.contains_key(".git/HEAD"));

        // Writes into `.git/objects`, `.git/hooks`, `.git/logs` must never surface as events.
        let _ = fs::write(tmp.0.join(".git/objects/ab/cd1234"), "obj");
        let _ = fs::write(tmp.0.join(".git/hooks/pre-commit"), "#!/bin/sh\n");
        let _ = fs::write(tmp.0.join(".git/logs/refs/heads/main"), "log\n");
        let noisy = backend.scan_at(t0 + Duration::from_millis(600));
        assert_eq!(noisy, Ok(WatchPoll::Idle), "git internals must be ignored");

        // An external worktree edit AND a branch switch (`.git/HEAD`) must both be detected.
        let _ = fs::write(tmp.0.join("src/a.rs"), "fn a() { let _ = 1; }\n");
        let _ = fs::write(tmp.0.join(".git/HEAD"), "ref: refs/heads/feature\n");
        let events = match backend.scan_at(t0 + Duration::from_millis(1200)) {
            Ok(WatchPoll::Events(ev)) => ev,
            other => panic!("expected events, got {other:?}"),
        };
        assert!(events.contains(&FsChangeEvent::Modified("src/a.rs".to_owned())));
        assert!(events.contains(&FsChangeEvent::Modified(".git/HEAD".to_owned())));
        assert!(
            !events
                .iter()
                .any(|e| format!("{e:?}").contains(".git/objects"))
        );
        assert!(
            !events
                .iter()
                .any(|e| format!("{e:?}").contains(".git/hooks"))
        );
    }

    #[test]
    fn live_watcher_reports_git_head_switch_within_one_second() {
        let tmp = TempDir::new("git-head-live");
        let _ = fs::create_dir_all(tmp.0.join(".git/refs/heads"));
        let _ = fs::write(tmp.0.join(".git/HEAD"), "ref: refs/heads/main\n");
        let _ = fs::write(tmp.0.join("hello.rs"), "fn main() {}\n");
        let backend =
            PollingFsWatchBackend::new(tmp.0.clone()).with_poll_interval(Duration::from_millis(50));
        let Ok(mut watcher) = WorkspaceWatcher::spawn(backend, || {}) else {
            panic!("failed to spawn WorkspaceWatcher");
        };
        // Let the initial baseline snapshot settle before switching branches.
        std::thread::sleep(Duration::from_millis(140));
        let switched_at = Instant::now();
        let _ = fs::write(tmp.0.join(".git/HEAD"), "ref: refs/heads/feature\n");

        let mut saw_head = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(WatchBatchOutcome::Incremental(events)) = watcher.drain_batch()
                && events.contains(&FsChangeEvent::Modified(".git/HEAD".to_owned()))
            {
                saw_head = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            saw_head,
            "`.git/HEAD` switch must surface as an incremental event"
        );
        assert!(
            switched_at.elapsed() <= Duration::from_secs(1),
            "branch switch detection must stay within 1s, took {:?}",
            switched_at.elapsed()
        );
        watcher.stop();
    }

    #[test]
    fn overflow_caps_entries_and_throttles_rescan_interval() {
        let tmp = TempDir::new("overflow");
        for i in 0..5 {
            let _ = fs::write(tmp.0.join(format!("f{i}.txt")), "x");
        }
        let mut backend = PollingFsWatchBackend::new(tmp.0.clone())
            .with_max_entries(3)
            .with_rescan_interval(Duration::from_secs(5));
        let t0 = Instant::now();
        assert_eq!(backend.scan_at(t0), Ok(WatchPoll::Overflow));
        // Inside the 5s throttle window, backend stays idle instead of busy-rescanning.
        assert_eq!(
            backend.scan_at(t0 + Duration::from_secs(2)),
            Ok(WatchPoll::Idle)
        );
        assert_eq!(
            backend.scan_at(t0 + Duration::from_secs(5)),
            Ok(WatchPoll::Overflow)
        );
    }

    #[test]
    fn integrates_with_workspace_watcher_and_stops_cleanly() {
        let tmp = TempDir::new("live");
        let _ = fs::write(tmp.0.join("hello.rs"), "fn main() {}\n");
        let woken = Arc::new(AtomicBool::new(false));
        let wake_flag = Arc::clone(&woken);
        let backend =
            PollingFsWatchBackend::new(tmp.0.clone()).with_poll_interval(Duration::from_millis(30));
        let Ok(mut watcher) = WorkspaceWatcher::spawn(backend, move || {
            wake_flag.store(true, Ordering::Release);
        }) else {
            panic!("failed to spawn WorkspaceWatcher");
        };
        std::thread::sleep(Duration::from_millis(80));
        let _ = fs::write(tmp.0.join("added.rs"), "pub fn added() {}\n");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_added = false;
        while Instant::now() < deadline {
            match watcher.drain_batch() {
                Some(WatchBatchOutcome::Incremental(events)) => {
                    if events.contains(&FsChangeEvent::Created("added.rs".to_owned())) {
                        saw_added = true;
                        break;
                    }
                }
                Some(WatchBatchOutcome::OverflowRescan {
                    reason: OverflowReason::KernelBufferOverflow,
                }) => break,
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert!(saw_added, "expected live incremental event for added.rs");
        assert!(woken.load(Ordering::Acquire));
        watcher.stop();
    }
}
