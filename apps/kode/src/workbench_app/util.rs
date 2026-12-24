// @author kongweiguang

//! Small workspace path and visible-source helpers used at the application boundary.

use std::path::{Path, PathBuf};

use kode_buffer::TextBuffer;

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
