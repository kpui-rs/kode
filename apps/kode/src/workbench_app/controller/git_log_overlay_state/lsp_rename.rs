// @author kongweiguang
#![deny(unsafe_code)]

//! Two-phase cross-file rename transaction engine.
//!
//! Routes every open tab (active and background) through `DocumentRegistry` + `UndoTree` using
//! provisional transactions for rollback safety, and verifies `(fnv1a_64, byte_len)` fingerprints
//! before atomically replacing closed files on disk.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::{ByteOffset, Edit, EditTransaction};
use kode_core::services::DocumentId;
use kode_lsp::TextEdit;

use super::super::super::KodeWorkbench;
use super::super::super::editor_ops::DocumentUndoState;
use crate::workbench_app::lsp::real_ops::PendingRenamePlan;

static NEXT_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Summary counts shown inside the rename preview confirmation dialog.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RenamePreviewSummary {
    pub(crate) file_count: usize,
    pub(crate) edit_count: usize,
    pub(crate) open_buffer_files: usize,
    pub(crate) closed_disk_files: usize,
}

/// Validated cursor rename eligibility snapshot before opening the preview dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PrepareRenameSnapshot {
    pub(crate) symbol: String,
    pub(crate) line: u64,
    pub(crate) col: u64,
    pub(crate) path: String,
}

struct PreparedOpenEdit {
    doc_id: DocumentId,
    label: String,
    edits: Vec<Edit>,
    inverse_edits: Vec<Edit>,
}

struct PreparedDiskEdit {
    path: PathBuf,
    label: String,
    original_bytes: Vec<u8>,
    updated_text: String,
    fingerprint: (u64, usize),
}

/// Computes the deterministic `(fnv1a_64, byte_len)` fingerprint used for optimistic disk checks.
#[must_use]
pub(crate) fn compute_disk_fingerprint(bytes: &[u8]) -> (u64, usize) {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash, bytes.len())
}

/// Resolves a normalized filesystem path key for case-insensitive matching on Windows.
fn normalized_path_key(root: &Path, raw: &str) -> String {
    let candidate = Path::new(raw);
    let abs = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    let canon = std::fs::canonicalize(&abs).unwrap_or(abs);
    let text = canon.to_string_lossy().replace('\\', "/");
    let stripped = text
        .strip_prefix("//?/")
        .or_else(|| text.strip_prefix("//./"))
        .unwrap_or(&text);
    if cfg!(windows) {
        stripped.to_ascii_lowercase()
    } else {
        stripped.to_owned()
    }
}

/// Builds a map from normalized disk path key to open `DocumentId` covering ALL open tabs.
fn open_document_map(workbench: &KodeWorkbench) -> BTreeMap<String, DocumentId> {
    let mut out = BTreeMap::new();
    for entry in workbench.registry.documents() {
        if let Some(path) = entry.buffer().metadata().path() {
            let key = normalized_path_key(&workbench.root, &path.to_string_lossy());
            out.insert(key, entry.document_id());
        }
    }
    out
}

/// Resolves and validates non-overlapping descending `Edit` operations against UTF-8 `source`.
fn resolve_buffer_edits(source: &str, edits: &[TextEdit]) -> Result<Vec<Edit>, String> {
    let mut resolved: Vec<(usize, usize, String)> = Vec::with_capacity(edits.len());
    for edit in edits {
        let start = super::super::utf8_pos_to_byte_offset(source, edit.range().start())?;
        let end = super::super::utf8_pos_to_byte_offset(source, edit.range().end())?;
        if start > end {
            return Err("invalid rename edit range".to_owned());
        }
        resolved.push((start, end, edit.new_text().to_owned()));
    }
    resolved.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    for pair in resolved.windows(2) {
        if pair[1].1 > pair[0].0 {
            return Err("overlapping rename edits rejected".to_owned());
        }
    }
    Ok(resolved
        .into_iter()
        .map(|(start, end, text)| Edit::new(ByteOffset(start as u64), ByteOffset(end as u64), text))
        .collect())
}

/// Applies validated descending edits to an in-memory UTF-8 string copy.
fn apply_edits_to_text(source: &str, edits: &[Edit]) -> String {
    let mut out = source.to_owned();
    for edit in edits {
        let start = edit.start().0 as usize;
        let end = edit.end().0 as usize;
        out.replace_range(start..end, edit.replacement());
    }
    out
}

/// Writes `content` via a unique sibling temp file + `sync_all` + atomic rename.
fn write_file_atomic_unique(path: &Path, content: &[u8]) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let seq = NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".kode-rename-tmp-{}-{seq}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(content)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("failed to stage {}: {err}", path.display()));
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("failed to replace {}: {err}", path.display()));
    }
    Ok(())
}

/// Summarizes how many open buffers and closed disk files a rename plan affects.
#[cfg(test)]
pub(super) fn summarize_plan(
    workbench: &KodeWorkbench,
    plan: &PendingRenamePlan,
) -> RenamePreviewSummary {
    let open_map = open_document_map(workbench);
    let mut summary = RenamePreviewSummary::default();
    for (path, edits) in &plan.files {
        if edits.is_empty() {
            continue;
        }
        summary.file_count = summary.file_count.saturating_add(1);
        summary.edit_count = summary.edit_count.saturating_add(edits.len());
        let key = normalized_path_key(&workbench.root, path);
        if open_map.contains_key(&key) {
            summary.open_buffer_files = summary.open_buffer_files.saturating_add(1);
        } else {
            summary.closed_disk_files = summary.closed_disk_files.saturating_add(1);
        }
    }
    summary
}

/// Applies a multi-file `PendingRenamePlan` with two-phase validation and rollback safety.
pub(super) fn apply_pending_rename_safe(
    workbench: &mut KodeWorkbench,
    plan: &PendingRenamePlan,
    expected_fingerprints: &BTreeMap<String, (u64, usize)>,
) -> Result<usize, String> {
    let (open_targets, disk_targets) = prepare_rename_targets(workbench, plan, expected_fingerprints)?;
    if open_targets.is_empty() && disk_targets.is_empty() {
        return Ok(0);
    }

    // Phase 2a: Apply all open-buffer edits inside provisional undo scopes for zero-residue rollback.
    let mut applied_open: Vec<&PreparedOpenEdit> = Vec::new();
    for target in &open_targets {
        if let Err(err) = apply_open_buffer_provisional(workbench, target.doc_id, &target.edits) {
            rollback_open_buffers(workbench, &applied_open);
            return Err(format!("rename aborted on {}: {err}", target.label));
        }
        applied_open.push(target);
    }

    // Phase 2b: Re-verify disk fingerprints and atomically write closed files with rollback.
    let mut written_backups: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for target in &disk_targets {
        if let Err(err) = commit_disk_target(target) {
            rollback_disk_files(&written_backups);
            rollback_open_buffers(workbench, &applied_open);
            return Err(err);
        }
        written_backups.push((target.path.clone(), target.original_bytes.clone()));
    }

    for target in &applied_open {
        if let Some(undo_state) = workbench.undo_history.get_mut(&target.doc_id) {
            undo_state.commit_provisional();
        }
    }
    let _ = workbench.refresh_active_document();
    Ok(open_targets.len().saturating_add(disk_targets.len()))
}

/// Phase 1: validates every open buffer and closed disk file before mutating anything.
fn prepare_rename_targets(
    workbench: &KodeWorkbench,
    plan: &PendingRenamePlan,
    expected_fingerprints: &BTreeMap<String, (u64, usize)>,
) -> Result<(Vec<PreparedOpenEdit>, Vec<PreparedDiskEdit>), String> {
    let open_map = open_document_map(workbench);
    let mut open_targets: Vec<PreparedOpenEdit> = Vec::new();
    let mut disk_targets: Vec<PreparedDiskEdit> = Vec::new();
    for (raw_path, text_edits) in &plan.files {
        if text_edits.is_empty() {
            continue;
        }
        let key = normalized_path_key(&workbench.root, raw_path);
        if let Some(&doc_id) = open_map.get(&key) {
            let entry = workbench
                .registry
                .document(doc_id)
                .ok_or_else(|| format!("open document missing for {raw_path}"))?;
            let buffer = entry.buffer();
            let bytes = buffer
                .read_range(ByteOffset(0), ByteOffset(buffer.len()))
                .map_err(|e| format!("failed to read open buffer {raw_path}: {e}"))?;
            let source = String::from_utf8(bytes)
                .map_err(|_| format!("open buffer {raw_path} is not valid UTF-8"))?;
            let edits = resolve_buffer_edits(&source, text_edits)?;
            let inverse_edits = build_inverse_edits(&source, &edits);
            open_targets.push(PreparedOpenEdit {
                doc_id,
                label: raw_path.clone(),
                edits,
                inverse_edits,
            });
        } else {
            let p = Path::new(raw_path);
            let abs = if p.is_absolute() { p.to_path_buf() } else { workbench.root.join(p) };
            let original_bytes = std::fs::read(&abs)
                .map_err(|e| format!("failed to read {}: {e}", abs.display()))?;
            let fingerprint = compute_disk_fingerprint(&original_bytes);
            if let Some(&expected) = expected_fingerprints.get(&key)
                && expected != fingerprint
            {
                return Err(format!(
                    "disk file modified externally since rename preview: {}",
                    abs.display()
                ));
            }
            let source = String::from_utf8(original_bytes.clone())
                .map_err(|_| format!("disk file {} is not valid UTF-8", abs.display()))?;
            let edits = resolve_buffer_edits(&source, text_edits)?;
            let updated_text = apply_edits_to_text(&source, &edits);
            disk_targets.push(PreparedDiskEdit {
                path: abs,
                label: raw_path.clone(),
                original_bytes,
                updated_text,
                fingerprint,
            });
        }
    }
    Ok((open_targets, disk_targets))
}

fn commit_disk_target(target: &PreparedDiskEdit) -> Result<(), String> {
    let current_bytes = std::fs::read(&target.path)
        .map_err(|err| format!("rename aborted while re-checking {}: {err}", target.label))?;
    if compute_disk_fingerprint(&current_bytes) != target.fingerprint {
        return Err(format!(
            "rename aborted: {} changed on disk during apply",
            target.label
        ));
    }
    write_file_atomic_unique(&target.path, target.updated_text.as_bytes())
}

/// Builds exact byte-for-byte inverse edits (in post-apply coordinate space, descending).
fn build_inverse_edits(original: &str, descending_edits: &[Edit]) -> Vec<Edit> {
    let mut ascending: Vec<&Edit> = descending_edits.iter().collect();
    ascending.sort_by_key(|e| (e.start().0, e.end().0));
    let mut delta: isize = 0;
    let mut inverse = Vec::with_capacity(ascending.len());
    for edit in ascending {
        let orig_start = edit.start().0 as usize;
        let orig_end = edit.end().0 as usize;
        let old_slice = original.get(orig_start..orig_end).unwrap_or("");
        let new_start = (orig_start as isize + delta).max(0) as u64;
        let new_end = new_start.saturating_add(edit.replacement().len() as u64);
        inverse.push(Edit::new(
            ByteOffset(new_start),
            ByteOffset(new_end),
            old_slice.to_owned(),
        ));
        delta += edit.replacement().len() as isize - (orig_end - orig_start) as isize;
    }
    inverse.sort_by(|a, b| b.start().0.cmp(&a.start().0).then(b.end().0.cmp(&a.end().0)));
    inverse
}

/// Applies one open-buffer multi-edit batch inside a provisional undo scope.
fn apply_open_buffer_provisional(
    workbench: &mut KodeWorkbench,
    doc_id: DocumentId,
    edits: &[Edit],
) -> Result<(), String> {
    let entry = workbench
        .registry
        .document_mut(doc_id)
        .ok_or_else(|| "open document unavailable".to_owned())?;
    let buffer = entry.buffer_mut();
    let undo_state: &mut DocumentUndoState = workbench.undo_history.entry(doc_id).or_default();
    undo_state.begin_provisional();
    let tx = EditTransaction::new(buffer.revision(), edits.to_vec(), None, None);
    let res = undo_state.apply_external_transaction(buffer, tx);
    if res.is_err() {
        let _ = undo_state.rollback_provisional(buffer);
    }
    res
}

fn rollback_open_buffers(workbench: &mut KodeWorkbench, applied: &[&PreparedOpenEdit]) {
    for target in applied.iter().rev() {
        let rolled = workbench
            .registry
            .document_mut(target.doc_id)
            .zip(workbench.undo_history.get_mut(&target.doc_id))
            .and_then(|(entry, undo_state)| {
                undo_state.rollback_provisional(entry.buffer_mut()).ok()
            })
            .unwrap_or(false);
        if !rolled {
            let _ = apply_open_buffer_provisional(workbench, target.doc_id, &target.inverse_edits);
            if let Some(undo_state) = workbench.undo_history.get_mut(&target.doc_id) {
                undo_state.commit_provisional();
            }
        }
    }
}

#[cfg(test)]
fn decode_file_uri_to_path(uri: &str) -> Option<String> {
    let raw = uri.strip_prefix("file://")?;
    let trimmed = if raw.starts_with('/')
        && raw.len() >= 3
        && raw.as_bytes()[1].is_ascii_alphabetic()
        && raw.as_bytes()[2] == b':'
    {
        &raw[1..]
    } else {
        raw.strip_prefix("localhost/").unwrap_or(raw)
    };
    let mut bytes = Vec::with_capacity(trimmed.len());
    let src = trimmed.as_bytes();
    let mut i = 0_usize;
    while i < src.len() {
        if src[i] == b'%'
            && i + 2 < src.len()
            && let (Some(hi), Some(lo)) = (hex_val(src[i + 1]), hex_val(src[i + 2]))
        {
            bytes.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        bytes.push(src[i]);
        i += 1;
    }
    let decoded = String::from_utf8(bytes).ok()?;
    Some(decoded.replace('\\', "/"))
}

#[cfg(test)]
const fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn rollback_disk_files(backups: &[(PathBuf, Vec<u8>)]) {
    for (path, original) in backups.iter().rev() {
        let _ = write_file_atomic_unique(path, original);
    }
}

#[cfg(test)]
#[path = "lsp_rename_tests.rs"]
mod tests;
