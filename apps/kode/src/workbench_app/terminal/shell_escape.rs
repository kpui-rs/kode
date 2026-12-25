// @author kongweiguang
#![deny(unsafe_code)]

//! Resize-settle debouncer (`150ms`) and injection-safe drag-drop shell path escaping.

use std::time::{Duration, Instant};

/// ConPTY resize debounce settling window (`150ms`).
pub(crate) const RESIZE_SETTLE_MS: u64 = 150;

/// Shell quoting dialect used when dropping files or paths into an active terminal.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellEscapeKind {
    PowerShell,
    Posix,
    Cmd,
}

/// Coalesces resize storms so ConPTY receives only the final settled `(cols, rows)`.
#[derive(Clone, Debug, Default)]
pub(crate) struct TerminalResizeDebouncer {
    pending: Option<(u16, u16, Instant)>,
}

impl TerminalResizeDebouncer {
    /// Schedules a resize, resetting the `RESIZE_SETTLE_MS` timer on every new event.
    #[cfg(test)]
    pub(crate) fn record_resize(&mut self, now: Instant, cols: u16, rows: u16) {
        self.pending = Some((cols.max(1), rows.max(1), now));
    }

    /// Emits the final `(cols, rows)` once `RESIZE_SETTLE_MS` has elapsed without further changes.
    pub(crate) fn poll_due(&mut self, now: Instant) -> Option<(u16, u16)> {
        let (cols, rows, since) = self.pending?;
        if now.saturating_duration_since(since) >= Duration::from_millis(RESIZE_SETTLE_MS) {
            self.pending = None;
            Some((cols, rows))
        } else {
            None
        }
    }
}

/// Quotes a filesystem path safely for drag-and-drop insertion without command injection risk.
#[cfg(test)]
#[must_use]
pub(crate) fn escape_path_for_shell(path: &str, kind: ShellEscapeKind) -> String {
    let cleaned: String = path.chars().filter(|c| !matches!(c, '\0' | '\r' | '\n')).collect();
    match kind {
        ShellEscapeKind::PowerShell => {
            format!("'{}'", cleaned.replace('\'', "''"))
        }
        ShellEscapeKind::Posix => {
            format!("'{}'", cleaned.replace('\'', "'\\''"))
        }
        ShellEscapeKind::Cmd => {
            let escaped = cleaned
                .replace('%', "%%")
                .replace('"', "\"\"");
            format!("\"{escaped}\"")
        }
    }
}
