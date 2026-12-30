// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "B/E global replace engine exercised by unit tests; controller dispatch not yet connected."
)]

//! Safe global replace engine with `(workspace_gen, file_id, content_hash)` revalidation,
//! atomic disk temp+sync+rename writes, dirty-buffer undo preservation, and honest reporting.

#[path = "replace_types.rs"]
mod types;
#[path = "replace_preview.rs"]
pub(crate) mod preview;

pub(crate) use self::types::{
    DirtyApplyError, GlobalReplaceHost, GlobalReplaceReport, OpenBufferState, ReplaceFileIssue,
    ReplaceMatchSpan, ReplaceSkipReason, ReplaceSnapshot,
};
pub(crate) use super::replace_regex::ReplacementTemplate;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::search::DiskFingerprint;

const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01b3;
static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Computes a deterministic 64-bit FNV-1a digest matching `kode_buffer`'s hash constants.
#[must_use]
pub(crate) fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV1A_OFFSET_BASIS;
    for &byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(FNV1A_PRIME);
    }
    hash
}

/// Validates that `relative_path` contains no parent traversal or absolute/prefix components
/// and canonicalizes the target beneath `canonical_root`.
pub(crate) fn resolve_workspace_file(
    canonical_root: &Path,
    relative_path: &str,
) -> Result<PathBuf, ReplaceSkipReason> {
    let rel = Path::new(relative_path);
    if rel.is_absolute()
        || rel.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(ReplaceSkipReason::PathOutsideWorkspace);
    }
    let candidate = canonical_root.join(rel);
    let canonical = fs::canonicalize(&candidate).map_err(|_| ReplaceSkipReason::MissingFile)?;
    if !canonical.starts_with(canonical_root) {
        return Err(ReplaceSkipReason::PathOutsideWorkspace);
    }
    if !canonical.is_file() {
        return Err(ReplaceSkipReason::MissingFile);
    }
    Ok(canonical)
}

/// Captures a preview-time snapshot fingerprint for one target file.
pub(crate) fn capture_file_snapshot(
    canonical_root: &Path,
    workspace_gen: u64,
    relative_path: &str,
    matches: Vec<ReplaceMatchSpan>,
    open_state: Option<OpenBufferState>,
) -> Result<ReplaceSnapshot, ReplaceFileIssue> {
    let canonical_path = resolve_workspace_file(canonical_root, relative_path)
        .map_err(|reason| ReplaceFileIssue::skipped(relative_path, reason, reason.label()))?;
    if matches.is_empty() {
        let reason = ReplaceSkipReason::NoMatchingSpans;
        return Err(ReplaceFileIssue::skipped(
            relative_path,
            reason,
            reason.label(),
        ));
    }
    if let Some(state) = open_state
        && state.dirty
    {
        return Ok(ReplaceSnapshot {
            workspace_gen,
            canonical_path,
            relative_path: relative_path.to_owned(),
            disk_fingerprint: None,
            content_hash: state.content_hash,
            open_dirty: true,
            document_revision: Some(state.revision),
            matches,
        });
    }
    let disk_fingerprint = DiskFingerprint::capture(&canonical_path).map_err(|error| {
        ReplaceFileIssue::failed(
            relative_path,
            format!("failed to fingerprint target file: {error}"),
        )
    })?;
    let raw_bytes = fs::read(&canonical_path).map_err(|error| {
        ReplaceFileIssue::failed(
            relative_path,
            format!("failed to read target file: {error}"),
        )
    })?;
    if raw_bytes.contains(&0) {
        let reason = ReplaceSkipReason::BinaryFile;
        return Err(ReplaceFileIssue::skipped(
            relative_path,
            reason,
            reason.label(),
        ));
    }
    if std::str::from_utf8(&raw_bytes).is_err() {
        let reason = ReplaceSkipReason::InvalidUtf8;
        return Err(ReplaceFileIssue::skipped(
            relative_path,
            reason,
            reason.label(),
        ));
    }
    Ok(ReplaceSnapshot {
        workspace_gen,
        canonical_path,
        relative_path: relative_path.to_owned(),
        disk_fingerprint: Some(disk_fingerprint),
        content_hash: fnv1a_64(&raw_bytes),
        open_dirty: false,
        document_revision: open_state.map(|state| state.revision),
        matches,
    })
}

/// Validates and executes a guarded literal global replace across every snapshot in order.
pub(crate) fn execute_global_replace(
    snapshots: &[ReplaceSnapshot],
    replacement: &str,
    host: &mut dyn GlobalReplaceHost,
) -> GlobalReplaceReport {
    let template = ReplacementTemplate::literal(replacement);
    execute_global_replace_with_template(snapshots, &template, host)
}

/// Validates and executes a guarded template-expanded global replace across every snapshot.
pub(crate) fn execute_global_replace_with_template(
    snapshots: &[ReplaceSnapshot],
    template: &ReplacementTemplate,
    host: &mut dyn GlobalReplaceHost,
) -> GlobalReplaceReport {
    let mut report = GlobalReplaceReport::default();
    let canonical_root = match fs::canonicalize(host.workspace_root()) {
        Ok(root) => root,
        Err(error) => {
            for snap in snapshots {
                report.failed.push(ReplaceFileIssue::failed(
                    snap.relative_path.clone(),
                    format!("workspace root unavailable: {error}"),
                ));
            }
            return report;
        }
    };
    let active_gen = host.workspace_gen();
    for snapshot in snapshots {
        match process_single_snapshot(snapshot, &canonical_root, active_gen, template, host) {
            Ok((applied, reload_needed)) => {
                report.replaced_files = report.replaced_files.saturating_add(1);
                report.replaced_matches = report.replaced_matches.saturating_add(applied);
                if reload_needed {
                    report
                        .reload_required_paths
                        .push(snapshot.relative_path.clone());
                }
            }
            Err(issue) => {
                if issue.reason.is_some() {
                    report.skipped.push(issue);
                } else {
                    report.failed.push(issue);
                }
            }
        }
    }
    report
}

/// Executes validation and mutation for one file snapshot, returning `(applied_matches, needs_reload)`.
fn process_single_snapshot(
    snapshot: &ReplaceSnapshot,
    canonical_root: &Path,
    active_gen: u64,
    template: &ReplacementTemplate,
    host: &mut dyn GlobalReplaceHost,
) -> Result<(usize, bool), ReplaceFileIssue> {
    let rel = snapshot.relative_path.as_str();
    if snapshot.workspace_gen != active_gen {
        let reason = ReplaceSkipReason::WorkspaceChanged;
        return Err(ReplaceFileIssue::skipped(rel, reason, reason.label()));
    }
    let canonical = resolve_workspace_file(canonical_root, rel)
        .map_err(|reason| ReplaceFileIssue::skipped(rel, reason, reason.label()))?;
    if canonical != snapshot.canonical_path {
        let reason = ReplaceSkipReason::StaleFileIdentity;
        return Err(ReplaceFileIssue::skipped(rel, reason, reason.label()));
    }
    let sorted_spans = validate_sorted_spans(&snapshot.matches)
        .map_err(|reason| ReplaceFileIssue::skipped(rel, reason, reason.label()))?;

    let open_state = host.open_buffer_state(&canonical);
    if let Some(state) = open_state
        && state.dirty
    {
        if !snapshot.open_dirty
            || snapshot.document_revision != Some(state.revision)
            || snapshot.content_hash != state.content_hash
        {
            let reason = ReplaceSkipReason::StaleRevision;
            return Err(ReplaceFileIssue::skipped(rel, reason, reason.label()));
        }
        let applied = host
            .apply_dirty_buffer_with_template(&canonical, state.revision, &sorted_spans, template)
            .map_err(|error| match error {
                DirtyApplyError::Stale(reason) => {
                    ReplaceFileIssue::skipped(rel, reason, reason.label())
                }
                DirtyApplyError::Failed(message) => ReplaceFileIssue::failed(rel, message),
            })?;
        return Ok((applied, false));
    }
    if snapshot.open_dirty {
        let reason = ReplaceSkipReason::StaleRevision;
        return Err(ReplaceFileIssue::skipped(rel, reason, reason.label()));
    }

    let applied = replace_clean_disk_file(snapshot, &canonical, &sorted_spans, template)?;
    let reload_needed = open_state.is_some();
    if reload_needed {
        host.mark_clean_buffer_for_reload(&canonical);
    }
    Ok((applied, reload_needed))
}

/// Verifies disk identity and content hash, builds new bytes, and writes atomically via temp+sync+rename.
fn replace_clean_disk_file(
    snapshot: &ReplaceSnapshot,
    canonical: &Path,
    sorted_spans: &[ReplaceMatchSpan],
    template: &ReplacementTemplate,
) -> Result<usize, ReplaceFileIssue> {
    let rel = snapshot.relative_path.as_str();
    let expected_fp = snapshot.disk_fingerprint.ok_or_else(|| {
        let reason = ReplaceSkipReason::StaleFileIdentity;
        ReplaceFileIssue::skipped(rel, reason, reason.label())
    })?;
    let current_fp = DiskFingerprint::capture(canonical).map_err(|error| {
        ReplaceFileIssue::failed(rel, format!("failed to re-fingerprint file: {error}"))
    })?;
    if !same_file_identity(expected_fp, current_fp) {
        let reason = ReplaceSkipReason::StaleFileIdentity;
        return Err(ReplaceFileIssue::skipped(rel, reason, reason.label()));
    }

    let raw_bytes = fs::read(canonical).map_err(|error| {
        ReplaceFileIssue::failed(rel, format!("failed to re-read target file: {error}"))
    })?;
    if raw_bytes.contains(&0) {
        let reason = ReplaceSkipReason::BinaryFile;
        return Err(ReplaceFileIssue::skipped(rel, reason, reason.label()));
    }
    let text = std::str::from_utf8(&raw_bytes).map_err(|_| {
        let reason = ReplaceSkipReason::InvalidUtf8;
        ReplaceFileIssue::skipped(rel, reason, reason.label())
    })?;
    if fnv1a_64(&raw_bytes) != snapshot.content_hash {
        let reason = ReplaceSkipReason::StaleContent;
        return Err(ReplaceFileIssue::skipped(rel, reason, reason.label()));
    }

    let (updated_text, applied) = replace_spans_in_text_with_template(text, sorted_spans, template)
        .map_err(|reason| ReplaceFileIssue::skipped(rel, reason, reason.label()))?;

    let pre_rename_fp = DiskFingerprint::capture(canonical).map_err(|error| {
        ReplaceFileIssue::failed(rel, format!("failed to verify file before rename: {error}"))
    })?;
    if pre_rename_fp != current_fp {
        let reason = ReplaceSkipReason::StaleContent;
        return Err(ReplaceFileIssue::skipped(rel, reason, reason.label()));
    }
    write_file_atomic(canonical, updated_text.as_bytes()).map_err(|error| {
        ReplaceFileIssue::failed(rel, format!("atomic file replace failed: {error}"))
    })?;
    Ok(applied)
}

/// Checks physical volume and file index equality when both platforms expose non-zero IDs.
const fn same_file_identity(expected: DiskFingerprint, actual: DiskFingerprint) -> bool {
    if expected.volume_serial != 0 || expected.file_index != 0 {
        expected.volume_serial == actual.volume_serial && expected.file_index == actual.file_index
    } else {
        expected.file_size == actual.file_size && expected.last_write_time == actual.last_write_time
    }
}

/// Returns spans sorted ascending by `start_byte`, rejecting empty or overlapping sets.
pub(crate) fn validate_sorted_spans(
    spans: &[ReplaceMatchSpan],
) -> Result<Vec<ReplaceMatchSpan>, ReplaceSkipReason> {
    if spans.is_empty() {
        return Err(ReplaceSkipReason::NoMatchingSpans);
    }
    let mut sorted = spans.to_vec();
    sorted.sort_by_key(|span| (span.start_byte, span.end_byte));
    let mut prev_end = 0_usize;
    for (idx, span) in sorted.iter().enumerate() {
        if span.start_byte >= span.end_byte {
            return Err(ReplaceSkipReason::NoMatchingSpans);
        }
        if idx > 0 && span.start_byte < prev_end {
            return Err(ReplaceSkipReason::NoMatchingSpans);
        }
        prev_end = span.end_byte;
    }
    Ok(sorted)
}

/// Applies sorted non-overlapping spans with literal replacement text.
pub(crate) fn replace_spans_in_text(
    text: &str,
    sorted_spans: &[ReplaceMatchSpan],
    replacement: &str,
) -> Result<(String, usize), ReplaceSkipReason> {
    let template = ReplacementTemplate::literal(replacement);
    replace_spans_in_text_with_template(text, sorted_spans, &template)
}

/// Applies sorted non-overlapping spans after verifying UTF-8 boundaries, expected text, and
/// expanding `template` identically to replace previews.
pub(crate) fn replace_spans_in_text_with_template(
    text: &str,
    sorted_spans: &[ReplaceMatchSpan],
    template: &ReplacementTemplate,
) -> Result<(String, usize), ReplaceSkipReason> {
    if sorted_spans.is_empty() {
        return Err(ReplaceSkipReason::NoMatchingSpans);
    }
    let mut out = text.to_owned();
    let mut applied = 0_usize;
    for span in sorted_spans.iter().rev() {
        let Some(actual) = out.get(span.start_byte..span.end_byte) else {
            return Err(ReplaceSkipReason::StaleContent);
        };
        if actual != span.expected_text {
            return Err(ReplaceSkipReason::StaleContent);
        }
        let resolved = template.resolve(actual);
        out.replace_range(span.start_byte..span.end_byte, &resolved);
        applied = applied.saturating_add(1);
    }
    Ok((out, applied))
}

/// Writes `bytes` to a unique sibling temp file, syncs to disk, closes, and atomically renames.
pub(crate) fn write_file_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = target.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "target file has no parent directory",
        )
    })?;
    let mut temp_path = None;
    let mut file = None;
    for _ in 0..32 {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".kode-replace-{}-{seq}.tmp", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(handle) => {
                temp_path = Some(candidate);
                file = Some(handle);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let (Some(temp_path), Some(mut file)) = (temp_path, file) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to allocate unique temp file for atomic replace",
        ));
    };
    let write_result = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    // Close the file handle before renaming (required on Windows).
    drop(file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp_path, target) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
