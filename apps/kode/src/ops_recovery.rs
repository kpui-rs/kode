// @author kongweiguang
#![deny(unsafe_code)]

//! Corrupt JSONC backup recovery and bounded structured log ring for the Logs panel.

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Maximum retained entries inside the in-memory structured Logs panel ring.
pub(crate) const MAX_LOG_RING_ENTRIES: usize = 512;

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
}
