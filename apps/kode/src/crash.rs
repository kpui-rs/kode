// @author kongweiguang
#![deny(unsafe_code)]

//! Local-only bounded panic crash logging (`64 KiB` rotation) with zero implicit telemetry.
//!
//! Writes panic metadata (timestamp, version, OS/arch, thread, location, truncated message)
//! to `<state_dir>/crash.log`, rotating to `crash.log.old` once exceeding `MAX_LOG_BYTES`.
//! Minidump capture is strictly opt-in and never uploaded automatically.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum `crash.log` size in bytes before rotating to `crash.log.old`.
pub(crate) const MAX_CRASH_LOG_BYTES: u64 = 64 * 1024;
/// Maximum retained panic message length in Unicode scalar characters.
pub(crate) const MAX_CRASH_MESSAGE_CHARS: usize = 2_000;

/// Installs the local rotating panic logger chained ahead of the previous hook.
pub(crate) fn install_panic_hook(state_dir: Option<PathBuf>) {
    let Some(dir) = state_dir else {
        return;
    };
    let path = dir.join("crash.log");
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = append_rotated(&path, &format_panic(info), MAX_CRASH_LOG_BYTES);
        previous(info);
    }));
}

/// Formats one panic hook payload into a bounded plain-text diagnostic entry.
fn format_panic(info: &PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("(no message)");
    let location = info
        .location()
        .map_or_else(|| "(unknown)".to_owned(), ToString::to_string);
    let thread = std::thread::current();
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format_entry(
        seconds,
        env!("CARGO_PKG_VERSION"),
        thread.name().unwrap_or("(unnamed)"),
        &location,
        message,
    )
}

/// Renders one deterministic crash log entry (pure helper for unit tests).
pub(crate) fn format_entry(
    unix_secs: u64,
    version: &str,
    thread_name: &str,
    location: &str,
    message: &str,
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "time: {unix_secs}\nversion: {version}\nsystem: {} {}\nthread: {thread_name}\nlocation: {location}",
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    let truncated: String = message.chars().take(MAX_CRASH_MESSAGE_CHARS).collect();
    let _ = writeln!(out, "message: {truncated}\n");
    out
}

/// Appends `entry` to `path`, rotating to `crash.log.old` if `path` exceeds `max_bytes`.
pub(crate) fn append_rotated(path: &Path, entry: &str, max_bytes: u64) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::metadata(path).is_ok_and(|meta| meta.len() >= max_bytes) {
        let old = path.with_extension("log.old");
        let _ = fs::remove_file(&old);
        fs::rename(path, old)?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(entry.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_log_truncates_messages_and_rotates_past_limit() {
        let root = std::env::temp_dir().join(format!(
            "kode-crash-log-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let path = root.join("crash.log");
        let huge = "x".repeat(MAX_CRASH_MESSAGE_CHARS + 500);
        let entry = format_entry(1234, "0.1.0", "main", "src/lib.rs:9", &huge);
        assert!(entry.contains("version: 0.1.0"));
        assert!(entry.contains("location: src/lib.rs:9"));
        assert!(entry.len() < MAX_CRASH_MESSAGE_CHARS + 200);

        append_rotated(&path, &entry, 256).unwrap_or_else(|e| panic!("first append: {e}"));
        assert!(path.exists());
        append_rotated(&path, "second entry\n", 256)
            .unwrap_or_else(|e| panic!("second append: {e}"));
        let old = root.join("crash.log.old");
        assert!(old.exists(), "expected rotation to crash.log.old");
        assert_eq!(fs::read_to_string(&path).unwrap_or_default(), "second entry\n");
        let _ = fs::remove_dir_all(&root);
    }
}
