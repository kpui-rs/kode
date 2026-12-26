// @author kongweiguang
#![deny(unsafe_code)]

//! Corrupt JSONC backup recovery and bounded structured log ring for the Logs panel.

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// Maximum retained entries inside the in-memory structured Logs panel ring.
pub(crate) const MAX_LOG_RING_ENTRIES: usize = 512;

static SAFE_MODE: AtomicBool = AtomicBool::new(false);
static STARTUP_LOG: OnceLock<Mutex<LogRingBuffer>> = OnceLock::new();

fn global_log_ring() -> &'static Mutex<LogRingBuffer> {
    STARTUP_LOG.get_or_init(|| Mutex::new(LogRingBuffer::default()))
}

/// Serializes unit tests that mutate the global `SAFE_MODE` flag or startup log ring.
#[cfg(test)]
pub(crate) fn test_global_ops_guard() -> std::sync::MutexGuard<'static, ()> {
    static TEST_GUARD: OnceLock<Mutex<()>> = OnceLock::new();
    TEST_GUARD
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Enables or disables process-wide `--safe-mode` (skips custom user themes and plugins).
pub(crate) fn set_safe_mode(enabled: bool) {
    SAFE_MODE.store(enabled, Ordering::Release);
}

/// Returns whether the current process was launched with `--safe-mode`.
pub(crate) fn is_safe_mode() -> bool {
    SAFE_MODE.load(Ordering::Acquire)
}

/// Appends one structured entry into the process-wide `LogRingBuffer` backing the Logs panel.
pub(crate) fn record_log(level: LogLevel, subsystem: &str, message: &str) {
    if let Ok(mut ring) = global_log_ring().lock() {
        ring.push(level, subsystem, message);
    }
}

/// Drains all buffered startup/runtime entries from the global `LogRingBuffer`.
pub(crate) fn take_logs() -> Vec<LogEntry> {
    global_log_ring().lock().map_or_else(
        |_| Vec::new(),
        |mut ring| {
            let drained: Vec<LogEntry> = ring.entries.iter().cloned().collect();
            ring.clear();
            drained
        },
    )
}

/// Copies a corrupt config file to `<path>.corrupt.bak` while leaving the original untouched.
pub(crate) fn recover_corrupt_settings_file(path: &Path, error: &str) -> Option<PathBuf> {
    if !path.is_file() {
        return None;
    }
    let bak = PathBuf::from(format!("{}.corrupt.bak", path.display()));
    match fs::copy(path, &bak) {
        Ok(_) => {
            record_log(
                LogLevel::Warn,
                "settings-recovery",
                &format!("{} ({error})", bak.display()),
            );
            Some(bak)
        }
        Err(io_err) => {
            record_log(
                LogLevel::Error,
                "settings",
                &format!("backup failed for {}: {io_err} ({error})", path.display()),
            );
            None
        }
    }
}

/// Severity level for structured workbench log records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    /// Short ASCII badge label for log filtering and display.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

/// One structured log entry stored inside `LogRingBuffer`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogEntry {
    pub(crate) level: LogLevel,
    pub(crate) subsystem: String,
    pub(crate) message: String,
}

/// Fixed-capacity FIFO ring buffer backing the Logs diagnostic panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LogRingBuffer {
    entries: VecDeque<LogEntry>,
}

impl LogRingBuffer {
    /// Appends one structured entry, evicting the oldest record when full.
    pub(crate) fn push(&mut self, level: LogLevel, subsystem: &str, message: &str) {
        if self.entries.len() >= MAX_LOG_RING_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(LogEntry {
            level,
            subsystem: subsystem.to_owned(),
            message: message.to_owned(),
        });
    }

    /// Returns entries at or above `min_level` in chronological order.
    pub(crate) fn filtered(&self, min_level: LogLevel) -> Vec<&LogEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.level >= min_level)
            .collect()
    }

    /// Clears all buffered entries.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns the total number of retained entries.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Preserves a corrupt JSONC config file as `<file>.corrupt.bak` before restoring defaults.
///
/// Never silently deletes user edits; returns the backup path written when recovery succeeds.
pub(crate) fn backup_corrupt_jsonc(path: &Path) -> io::Result<Option<PathBuf>> {
    if !path.is_file() {
        return Ok(None);
    }
    let backup = PathBuf::from(format!("{}.corrupt.bak", path.display()));
    let _ = fs::remove_file(&backup);
    fs::rename(path, &backup)?;
    Ok(Some(backup))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_jsonc_moves_to_bak_without_losing_user_bytes() {
        let root = std::env::temp_dir().join(format!(
            "kode-corrupt-bak-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::create_dir_all(&root);
        let cfg = root.join("settings.jsonc");
        let broken = "{ invalid jsonc // keep me";
        fs::write(&cfg, broken).unwrap_or_else(|e| panic!("write: {e}"));
        let bak = backup_corrupt_jsonc(&cfg)
            .unwrap_or_else(|e| panic!("backup: {e}"))
            .unwrap_or_else(|| panic!("expected backup path"));
        assert!(!cfg.exists());
        assert_eq!(bak.file_name().and_then(|n| n.to_str()), Some("settings.jsonc.corrupt.bak"));
        assert_eq!(fs::read_to_string(&bak).unwrap_or_default(), broken);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn log_ring_buffer_caps_entries_and_filters_by_severity() {
        let mut ring = LogRingBuffer::default();
        for idx in 0..(MAX_LOG_RING_ENTRIES + 20) {
            ring.push(
                if idx % 2 == 0 { LogLevel::Debug } else { LogLevel::Error },
                "core",
                &format!("msg-{idx}"),
            );
        }
        assert_eq!(ring.len(), MAX_LOG_RING_ENTRIES);
        assert_eq!(ring.filtered(LogLevel::Warn).len(), MAX_LOG_RING_ENTRIES / 2);
        assert_eq!(ring.filtered(LogLevel::Error)[0].level.label(), "ERROR");
        ring.clear();
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn safe_mode_and_global_log_ring_drain_cleanly() {
        let _guard = test_global_ops_guard();
        let _ = take_logs();
        set_safe_mode(true);
        assert!(is_safe_mode());
        record_log(LogLevel::Info, "safe-mode", "enabled");
        let drained = take_logs();
        assert!(drained.iter().any(|e| e.subsystem == "safe-mode"));
        assert!(take_logs().is_empty());
        set_safe_mode(false);
        assert!(!is_safe_mode());
    }
}
