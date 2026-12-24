// @author kongweiguang

//! Small workspace path and visible-source helpers used at the application boundary.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::{ByteOffset, DocumentId, TextBuffer};

use super::editor::DocumentTab;

static NEXT_DOCUMENT_ID: AtomicU64 = AtomicU64::new(1);
const MAX_VISIBLE_LINES: u64 = 20;
const MAX_VISIBLE_LINE_BYTES: u64 = 4096;

/// Allocates a stable process-local ID without using a reserved zero value.
pub(crate) fn next_document_id() -> DocumentId {
    let raw = NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed).max(1);
    DocumentId::new(raw)
}

/// Reads one bounded first viewport and truncates long lines at valid UTF-8 boundaries.
pub(crate) fn visible_lines(tab: &DocumentTab) -> Vec<String> {
    let buffer = tab.buffer();
    let count = buffer.line_count().min(MAX_VISIBLE_LINES);
    let mut lines = Vec::new();
    for line in 0..count {
        let Ok(start) = buffer.line_to_offset(line) else {
            break;
        };
        let end = buffer
            .line_to_offset(line.saturating_add(1))
            .unwrap_or(ByteOffset(buffer.len()));
        let bounded_end = ByteOffset(start.0.saturating_add(MAX_VISIBLE_LINE_BYTES).min(end.0));
        let Ok(bytes) = buffer.read_range(start, bounded_end) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let line_text = text.trim_end_matches(['\r', '\n']);
        lines.push(line_text.chars().take(240).collect());
    }
    lines
}

/// Resolves the process workspace root for default native launch and CLI modes.
pub(crate) fn current_workspace_root() -> Result<PathBuf, String> {
    std::env::current_dir()
        .map_err(|error| format!("current workspace directory unavailable: {error}"))
}

/// Picks the first small UTF-8 entry file so new workspaces open real project source.
pub(super) fn startup_entry_file(root: &Path) -> Option<&'static str> {
    [
        "apps/kode/src/main.rs",
        "src/main.rs",
        "src/lib.rs",
        "Cargo.toml",
        "README.md",
    ]
    .into_iter()
    .find(|candidate| {
        let path = root.join(candidate);
        let Ok(metadata) = std::fs::metadata(&path) else {
            return false;
        };
        metadata.is_file()
            && metadata.len() <= 256 * 1024
            && std::fs::read(&path).is_ok_and(|bytes| std::str::from_utf8(&bytes).is_ok())
    })
}

/// Computes one-based line and Unicode-scalar column values for a bounded document offset.
#[allow(
    dead_code,
    reason = "The interactive editor host updates cursor status after document transactions."
)]
pub(crate) fn cursor_coordinates(buffer: &TextBuffer, offset: u64) -> Option<(u64, u64)> {
    if buffer.len() > 1024 * 1024 {
        return None;
    }
    let text = buffer.read_text().ok()?;
    let end = usize::try_from(offset)
        .unwrap_or(text.len())
        .min(text.len());
    let boundary = (0..=end)
        .rev()
        .find(|index| text.is_char_boundary(*index))?;
    let prefix = text.get(..boundary)?;
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() as u64 + 1;
    let column = prefix
        .rsplit('\n')
        .next()
        .map_or(1, |line| line.chars().count() as u64 + 1);
    Some((line, column))
}
