// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-dependency `180ms`-debounced background watcher for user JSONC theme hot-reload.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use super::theme_catalog::{ThemeCatalogSnapshot, is_theme_extension};

/// Quiet debounce window merging multi-event temp-file + rename saves into one reload.
pub(crate) const THEME_WATCH_DEBOUNCE: Duration = Duration::from_millis(180);

/// Directory state fingerprint for a user themes folder.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DirFingerprint {
    entries: Vec<(String, u64, Option<SystemTime>)>,
}

/// Background theme directory watcher emitting fresh `ThemeCatalogSnapshot`s on change.
#[derive(Debug)]
pub(crate) struct ThemeWatcher {
    stopping: Arc<AtomicBool>,
    rx: mpsc::Receiver<ThemeCatalogSnapshot>,
    worker: Option<JoinHandle<()>>,
}

impl ThemeWatcher {
    /// Starts watching `user_dir` on a dedicated thread with `180ms` quiet debounce.
    ///
    /// Handles directories that do not exist yet or are deleted and recreated while running.
    pub(crate) fn start(user_dir: PathBuf) -> std::io::Result<Self> {
        Self::start_with_debounce(user_dir, THEME_WATCH_DEBOUNCE)
    }

    /// Starts watching `user_dir` with an explicit debounce interval (useful for fast tests).
    pub(crate) fn start_with_debounce(
        user_dir: PathBuf,
        debounce: Duration,
    ) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopping);
        // Capture the baseline synchronously so writes occurring right after `start`
        // cannot race ahead of the worker thread and be swallowed as initial state.
        let initial_fingerprint = fingerprint_dir(&user_dir);
        let worker = thread::Builder::new()
            .name("kode-themes".to_owned())
            .spawn(move || watch_loop(user_dir, debounce, initial_fingerprint, stop, tx))?;
        Ok(Self {
            stopping,
            rx,
            worker: Some(worker),
        })
    }

    /// Non-blocking poll draining any newer reloaded snapshots down to the latest state.
    pub(crate) fn poll_latest(&self) -> Option<ThemeCatalogSnapshot> {
        let mut latest = None;
        while let Ok(snapshot) = self.rx.try_recv() {
            latest = Some(snapshot);
        }
        latest
    }
}

impl Drop for ThemeWatcher {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn watch_loop(
    user_dir: PathBuf,
    debounce: Duration,
    mut last_committed: DirFingerprint,
    stopping: Arc<AtomicBool>,
    tx: mpsc::Sender<ThemeCatalogSnapshot>,
) {
    let poll_step = debounce.min(Duration::from_millis(60)).max(Duration::from_millis(10));
    let mut pending: Option<(DirFingerprint, std::time::Instant)> = None;

    while !stopping.load(Ordering::Acquire) {
        thread::sleep(poll_step);
        if stopping.load(Ordering::Acquire) {
            break;
        }
        let current = fingerprint_dir(&user_dir);
        if current != last_committed {
            match &mut pending {
                Some((seen, since)) if *seen == current => {
                    if since.elapsed() >= debounce {
                        let snapshot = ThemeCatalogSnapshot::load(Some(&user_dir));
                        if tx.send(snapshot).is_err() {
                            break;
                        }
                        last_committed = current;
                        pending = None;
                    }
                }
                _ => {
                    pending = Some((current, std::time::Instant::now()));
                }
            }
        } else {
            pending = None;
        }
    }
}

fn fingerprint_dir(dir: &Path) -> DirFingerprint {
    let mut entries = Vec::new();
    let Ok(read_dir) = fs::read_dir(dir) else {
        return DirFingerprint { entries };
    };
    for entry in read_dir.filter_map(Result::ok) {
        let path = entry.path();
        if !is_theme_extension(&path) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().ok();
        let len = meta.as_ref().map_or(0, fs::Metadata::len);
        let modified = meta.and_then(|m| m.modified().ok());
        entries.push((name, len, modified));
    }
    entries.sort();
    DirFingerprint { entries }
}
