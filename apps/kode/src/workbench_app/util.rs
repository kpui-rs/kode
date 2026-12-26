// @author kongweiguang

//! Small workspace path and visible-source helpers used at the application boundary.

use std::path::{Path, PathBuf};

use kode_buffer::TextBuffer;

/// Resolves the process workspace root for default native launch and CLI modes.
pub(crate) fn current_workspace_root() -> Result<PathBuf, String> {
    std::env::current_dir()
        .map_err(|error| format!("current workspace directory unavailable: {error}"))
}

/// Builds a redacted semantic summary without creating a native window.
pub(crate) fn inspect_summary_json(root: impl AsRef<Path>) -> Result<String, String> {
    Ok(super::KodeWorkbench::new(root)?.inspect_summary().to_json())
}

/// Picks the first small UTF-8 entry file so new workspaces open real project source.
pub(super) fn startup_entry_file(root: &Path) -> Option<&'static str> {
    [
        "apps/kode/src/main.rs",
        "src/main.rs",
        "src/lib.rs",
        "main.rs",
        "lib.rs",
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

/// Computes one-based line and UTF-16 column values using bounded piece-table summaries.
pub(crate) fn cursor_coordinates(buffer: &TextBuffer, offset: u64) -> Option<(u64, u64)> {
    let clamped = offset.min(buffer.len());
    let boundary = floor_utf8_boundary(buffer, clamped)?;
    let position = buffer
        .offset_to_line_col(kode_buffer::ByteOffset(boundary))
        .ok()?;
    Some((
        position.line.saturating_add(1),
        position.utf16_column.saturating_add(1),
    ))
}

/// Walks backwards by at most 3 bytes to locate a valid UTF-8 scalar boundary.
pub(crate) fn floor_utf8_boundary(buffer: &TextBuffer, offset: u64) -> Option<u64> {
    let mut candidate = offset.min(buffer.len());
    for _ in 0..4 {
        if buffer
            .is_boundary(kode_buffer::ByteOffset(candidate))
            .ok()
            .unwrap_or(false)
        {
            return Some(candidate);
        }
        if candidate == 0 {
            break;
        }
        candidate -= 1;
    }
    None
}
