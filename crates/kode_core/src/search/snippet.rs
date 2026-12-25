// @author kongweiguang
#![deny(unsafe_code)]

//! Worker-side UTF-8-safe snippet clamping, search scope config, and CAS replace classification.

use std::ops::Range;
use std::sync::Arc;

use super::sha256::content_digest_256;

/// Maximum UTF-8 characters retained per worker-extracted snippet line.
pub const MAX_SNIPPET_CHARS: usize = 240;
/// Maximum file size scanned by default during global workspace search (16 MiB).
pub const MAX_GLOBAL_SEARCH_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum retained display hits before showing `50,000+`.
pub const MAX_GLOBAL_SEARCH_DISPLAY_HITS: usize = 50_000;
/// Input debounce duration before launching a new global search generation (ms).
pub const SEARCH_DELAY_MS: u64 = 300;
/// Arrow-key / click browse debounce before refreshing preview pane (ms).
pub const BROWSE_DELAY_MS: u64 = 75;
/// Maximum hits pushed in a single streaming worker batch.
pub const SEARCH_STREAM_BATCH_HITS: usize = 200;
/// Maximum interval between streaming worker flushes (ms).
pub const SEARCH_STREAM_FLUSH_MS: u64 = 16;

/// Returns the bounded background worker count: `(available_parallelism - 1).clamp(1, 8)`.
#[must_use]
pub fn worker_thread_count() -> usize {
    std::thread::available_parallelism()
        .map_or(2, std::num::NonZeroUsize::get)
        .saturating_sub(1)
        .clamp(1, 8)
}

/// Extracts and clamps a single-line UTF-8 snippet around `[match_start_byte, match_end_byte)`.
///
/// Rationale: minified single-line files (100 KB+) must never bloat UI memory or slice mid-codepoint;
/// centering around the match with `<= 240` chars keeps UI rendering strictly zero-I/O and panic-free.
#[must_use]
pub fn extract_clamped_snippet(
    line_text: &str,
    match_start_byte: usize,
    match_end_byte: usize,
) -> (Arc<str>, Range<usize>) {
    let single = line_text
        .trim_end_matches(['\r', '\n'])
        .lines()
        .next()
        .unwrap_or("");
    let lead = single.len().saturating_sub(single.trim_start().len());
    let trimmed = single[lead..].trim_end();
    if trimmed.is_empty() {
        return (Arc::from(""), 0..0);
    }
    let ms = floor_char_boundary(trimmed, match_start_byte.saturating_sub(lead));
    let me = ceil_char_boundary(trimmed, match_end_byte.saturating_sub(lead)).max(ms);
    let total_chars = trimmed.chars().count();
    if total_chars <= MAX_SNIPPET_CHARS {
        return (Arc::from(trimmed), ms..me);
    }
    let before_chars = trimmed[..ms].chars().count();
    let match_chars = trimmed[ms..me].chars().count();
    let context_before = 100_usize.min(MAX_SNIPPET_CHARS.saturating_sub(match_chars) / 2);
    let start_char = before_chars
        .saturating_sub(context_before)
        .min(total_chars.saturating_sub(MAX_SNIPPET_CHARS));
    let end_char = start_char.saturating_add(MAX_SNIPPET_CHARS).min(total_chars);
    let win_start = byte_index_of_char(trimmed, start_char);
    let win_end = byte_index_of_char(trimmed, end_char);
    let window = &trimmed[win_start..win_end];
    let local_s = floor_char_boundary(window, ms.saturating_sub(win_start));
    let local_e = ceil_char_boundary(window, me.saturating_sub(win_start)).max(local_s);
    (Arc::from(window), local_s..local_e)
}

/// Extracts the enclosing line slice and clamped snippet directly from a validated UTF-8 buffer.
#[must_use]
pub fn extract_snippet_from_buffer(
    text: &str,
    match_start: usize,
    match_end: usize,
) -> (Arc<str>, Range<usize>) {
    let clamped_s = floor_char_boundary(text, match_start);
    let clamped_e = ceil_char_boundary(text, match_end).max(clamped_s);
    let line_start = text[..clamped_s].rfind('\n').map_or(0, |pos| pos + 1);
    let line_end = text[clamped_s..]
        .find('\n')
        .map_or(text.len(), |rel| clamped_s + rel);
    let line_slice = &text[line_start..line_end];
    let local_s = clamped_s.saturating_sub(line_start);
    let local_e = clamped_e.min(line_end).saturating_sub(line_start);
    extract_clamped_snippet(line_slice, local_s, local_e)
}

/// Floor-aligns `byte_idx` onto a valid UTF-8 character boundary.
fn floor_char_boundary(s: &str, byte_idx: usize) -> usize {
    let mut idx = byte_idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Ceil-aligns `byte_idx` onto a valid UTF-8 character boundary.
fn ceil_char_boundary(s: &str, byte_idx: usize) -> usize {
    let mut idx = byte_idx.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

/// Returns the byte offset of the `char_idx`-th scalar value in `s`.
fn byte_index_of_char(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map_or(s.len(), |(byte_idx, _)| byte_idx)
}

/// Search traversal scope.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SearchScopeKind {
    /// Whole workspace root respecting ignore rules unless overridden.
    #[default]
    Project,
    /// Restricted to a workspace-relative subdirectory.
    Directory(String),
    /// Restricted strictly to currently open editor tabs (including untitled buffers).
    OpenOnly,
}

/// Display grouping mode shared by sidebar, bottom dock, and search editor views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchViewMode {
    /// Hierarchical collapsible file/folder result tree.
    #[default]
    Tree,
    /// Flat `path:line · snippet` list.
    Flat,
}

/// Complete search scope and filtering configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchScopeConfig {
    /// Target scope (`Project`, `Directory`, or `OpenOnly`).
    pub kind: SearchScopeKind,
    /// Comma/list include globs.
    pub include_globs: Vec<String>,
    /// Comma/list exclude globs.
    pub exclude_globs: Vec<String>,
    /// Optional quick file-mask filter from Find in Files dialog.
    pub file_mask: Option<String>,
    /// Whether `.gitignore`d files are searched.
    pub include_ignored: bool,
    /// Flat or tree grouping mode.
    pub view_mode: SearchViewMode,
}

/// Per-file outcome returned when reconciling Global Replace All with open buffers and disk CAS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplaceReloadAction {
    /// Clean open buffer reloaded cleanly from updated disk contents.
    ReloadedClean(String),
    /// Dirty open buffer preserved without silent overwrite and queued for conflict review.
    ConflictDirtyBuffer {
        /// Normalized relative path (or untitled tab label).
        path: String,
        /// Whether disk bytes were updated behind the dirty buffer.
        disk_updated: bool,
    },
    /// Disk file changed externally since snapshot capture (CAS mismatch); skipped safely.
    SkippedExternalModified(String),
    /// Replacement or disk write failed with an explicit error reason.
    Failed {
        /// Normalized relative path.
        path: String,
        /// Human-readable OS or validation error detail.
        reason: String,
    },
}

/// Snapshot metadata verified before executing a disk CAS replacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CasFileSnapshot {
    /// File byte size at search/preview time.
    pub file_size: u64,
    /// Modified timestamp in nanoseconds (or 0 if unavailable).
    pub file_mtime_ns: u64,
    /// SHA-256 content digest at search/preview time.
    pub content_digest: [u8; 32],
}

impl CasFileSnapshot {
    /// Captures CAS metadata directly from raw file bytes and optional OS stat values.
    #[must_use]
    pub fn from_bytes(bytes: &[u8], file_mtime_ns: u64) -> Self {
        Self {
            file_size: bytes.len() as u64,
            file_mtime_ns,
            content_digest: content_digest_256(bytes),
        }
    }

    /// Returns whether `current_bytes` still matches the preview-time digest and byte length.
    #[must_use]
    pub fn matches_bytes(self, current_bytes: &[u8]) -> bool {
        self.file_size == current_bytes.len() as u64
            && self.content_digest == content_digest_256(current_bytes)
    }
}

/// Decision produced by [`GlobalReplacePlanner::classify_target`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplacePlanDecision {
    /// Safe to apply directly in memory (untitled buffer in `OpenOnly` mode; skips disk CAS).
    ApplyInMemoryUntitled,
    /// Safe to run CAS check on disk and reload clean open buffer if mounted.
    ApplyDiskWithCas {
        /// Whether an open clean buffer needs reload after atomic disk replacement.
        reload_open_buffer: bool,
    },
    /// Open buffer has unsaved edits; divert to conflict review queue without overwriting.
    DivertDirtyConflict,
    /// Preview-time CAS digest mismatches current disk contents.
    SkipExternalModified,
}

/// Live editor/buffer state of a candidate replace target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceTargetState {
    /// Open in-memory untitled tab with no backing disk path.
    Untitled,
    /// Closed workspace file backed on disk.
    Closed,
    /// Open workspace file with no unsaved edits.
    OpenClean,
    /// Open workspace file with unsaved edits.
    OpenDirty,
}

/// Stateless planner deciding disk CAS vs untitled in-memory vs dirty-conflict handling.
#[derive(Clone, Copy, Debug, Default)]
pub struct GlobalReplacePlanner;

impl GlobalReplacePlanner {
    /// Classifies one replace target while enforcing dirty-buffer and CAS safety invariants.
    #[must_use]
    pub fn classify_target(
        target_state: ReplaceTargetState,
        expected_cas: Option<CasFileSnapshot>,
        current_disk_bytes: Option<&[u8]>,
    ) -> ReplacePlanDecision {
        match target_state {
            ReplaceTargetState::Untitled => return ReplacePlanDecision::ApplyInMemoryUntitled,
            ReplaceTargetState::OpenDirty => return ReplacePlanDecision::DivertDirtyConflict,
            ReplaceTargetState::Closed | ReplaceTargetState::OpenClean => {}
        }
        if let (Some(expected), Some(actual)) = (expected_cas, current_disk_bytes)
            && !expected.matches_bytes(actual)
        {
            return ReplacePlanDecision::SkipExternalModified;
        }
        ReplacePlanDecision::ApplyDiskWithCas {
            reload_open_buffer: target_state == ReplaceTargetState::OpenClean,
        }
    }
}

#[cfg(test)]
#[path = "snippet_tests.rs"]
mod tests;
