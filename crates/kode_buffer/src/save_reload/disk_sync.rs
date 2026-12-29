// @author kongweiguang
#![deny(unsafe_code)]

//! Atomic `SaveJob` (temp file + `sync_all` + rename) and external reload detector
//! featuring a Winc-style tail-append fast-path and dirty-buffer conflict guard.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use super::SaveReloadError;
use super::encoding::{EncodingSpec, decode_bytes, encode_text};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Snapshot of a file's size, mtime, and FNV-1a content fingerprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskStamp {
    /// Raw file size in bytes on disk.
    pub len: u64,
    /// Last modification timestamp in nanoseconds since UNIX epoch, when available.
    pub modified_ns: Option<u128>,
    /// 64-bit FNV-1a digest over the raw disk bytes.
    pub fnv1a_64: u64,
}

/// Classification of an external filesystem change relative to an open document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalReloadKind {
    /// Disk bytes match the baseline stamp identically.
    Unchanged,
    /// File grew strictly by appending bytes at EOF; carries only the decoded new tail.
    AppendedTail(String),
    /// File contents changed outside a simple tail append (or encoding shifted).
    FullReload(String, EncodingSpec),
    /// File changed on disk while the in-memory document has unsaved edits.
    ConflictDirty,
    /// File was deleted or moved away from its path.
    MissingOnDisk,
}

/// Result returned when an atomic save job succeeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveJobResult {
    /// Total encoded byte count flushed to disk.
    pub written_bytes: usize,
    /// New on-disk stamp recorded immediately after atomic rename.
    pub stamp: DiskStamp,
    /// Effective encoding specification written.
    pub spec: EncodingSpec,
}

const STREAM_BUF_BYTES: usize = 64 * 1024;

/// Computes a `DiskStamp` directly from raw bytes and an optional mtime.
#[must_use]
pub fn stamp_file_bytes(bytes: &[u8], modified_ns: Option<u128>) -> DiskStamp {
    DiskStamp {
        len: bytes.len() as u64,
        modified_ns,
        fnv1a_64: fnv1a_64(bytes),
    }
}

/// Computes a `DiskStamp` by streaming `path` in fixed 64 KiB chunks without full-file allocation.
pub fn stamp_file_streaming(path: &Path) -> Result<DiskStamp, SaveReloadError> {
    let meta = fs::metadata(path)?;
    let len = meta.len();
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos());
    let mut file = File::open(path)?;
    stamp_reader_streaming(&mut file, len, modified_ns)
}

/// Computes a `DiskStamp` from any reader using a fixed 64 KiB buffer.
pub fn stamp_reader_streaming(
    reader: &mut impl Read,
    len: u64,
    modified_ns: Option<u128>,
) -> Result<DiskStamp, SaveReloadError> {
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    let mut total = 0_u64;
    let mut buf = vec![0_u8; STREAM_BUF_BYTES].into_boxed_slice();
    loop {
        let count = reader.read(&mut buf)?;
        if count == 0 {
            break;
        }
        hash = fnv1a_update(hash, &buf[..count]);
        total = total.saturating_add(count as u64);
    }
    let _ = len;
    Ok(DiskStamp {
        len: total,
        modified_ns,
        fnv1a_64: hash,
    })
}

/// Saves `text` atomically via sibling temp file, `sync_all()`, and `rename`.
///
/// Encoding failures happen before any file is created on disk, and temp files are
/// removed best-effort if write, sync, or rename fails.
pub fn save_atomic(
    path: &Path,
    text: &str,
    spec: EncodingSpec,
) -> Result<SaveJobResult, SaveReloadError> {
    let encoded = encode_text(text, spec)?;
    let temp_path = unique_sibling_temp_path(path)?;
    let write_result = (|| -> Result<(), SaveReloadError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(&encoded)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    let modified_ns = file_modified_ns(path);
    Ok(SaveJobResult {
        written_bytes: encoded.len(),
        stamp: stamp_file_bytes(&encoded, modified_ns),
        spec,
    })
}

/// Checks `path` against `baseline`, choosing append fast-path or dirty conflict guard.
pub fn check_external_change(
    path: &Path,
    baseline: &DiskStamp,
    is_dirty: bool,
    current_spec: EncodingSpec,
) -> Result<ExternalReloadKind, SaveReloadError> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ExternalReloadKind::MissingOnDisk);
        }
        Err(err) => return Err(err.into()),
    };
    let disk_len = meta.len();

    if disk_len > baseline.len
        && is_append_compatible(current_spec)
        && let Some(tail) = try_read_appended_tail(path, baseline, current_spec)?
    {
        return if is_dirty {
            Ok(ExternalReloadKind::ConflictDirty)
        } else {
            Ok(ExternalReloadKind::AppendedTail(tail))
        };
    }

    let now_stamp = stamp_file_streaming(path)?;
    if now_stamp.len == baseline.len && now_stamp.fnv1a_64 == baseline.fnv1a_64 {
        return Ok(ExternalReloadKind::Unchanged);
    }
    if is_dirty {
        return Ok(ExternalReloadKind::ConflictDirty);
    }
    let full_bytes = fs::read(path)?;
    let (decoded, spec) = decode_bytes(&full_bytes, None)?;
    Ok(ExternalReloadKind::FullReload(decoded, spec))
}

fn is_append_compatible(spec: EncodingSpec) -> bool {
    matches!(spec.encoding, crate::buffer::TextEncoding::Utf8)
}

fn try_read_appended_tail(
    path: &Path,
    baseline: &DiskStamp,
    spec: EncodingSpec,
) -> Result<Option<String>, SaveReloadError> {
    let mut file = File::open(path)?;
    let mut remaining = baseline.len;
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    let mut buf = vec![0_u8; STREAM_BUF_BYTES].into_boxed_slice();
    while remaining > 0 {
        let want = remaining.min(STREAM_BUF_BYTES as u64) as usize;
        file.read_exact(&mut buf[..want])?;
        hash = fnv1a_update(hash, &buf[..want]);
        remaining -= want as u64;
    }
    if hash != baseline.fnv1a_64 {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(baseline.len))?;
    let mut tail_bytes = Vec::new();
    file.read_to_end(&mut tail_bytes)?;
    let (tail, _) = decode_bytes(&tail_bytes, Some((spec.encoding, false)))?;
    Ok(Some(tail))
}

fn unique_sibling_temp_path(target: &Path) -> Result<PathBuf, SaveReloadError> {
    let parent = target.parent().ok_or(SaveReloadError::InvalidPath)?;
    let name = target
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(SaveReloadError::InvalidPath)?;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    Ok(dir.join(format!(".{name}.{pid}.{seq}.tmp")))
}

fn file_modified_ns(path: &Path) -> Option<u128> {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    fnv1a_update(0xCBF2_9CE4_8422_2325_u64, bytes)
}

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01B3_u64);
    }
    hash
}
