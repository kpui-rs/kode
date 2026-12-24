// @author kongweiguang
#![deny(unsafe_code)]

//! Lock-aware stale generation cleanup that is safe to interrupt at any point.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::buffer::persistence::manifest::{WalGeneration, read_manifest};

use super::super::journal;
use super::super::stream_lock::StreamLock;
use super::{RecoveryResult, RecoveryStream};

/// Counters from one best-effort stale cleanup pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanupReport {
    /// Number of manifests inspected.
    pub scanned: usize,
    /// Number of non-active generation files removed.
    pub removed: usize,
    /// Number of streams skipped because their lock or identity was not safe.
    pub skipped: usize,
}

impl RecoveryStream {
    /// Runs a stale cleanup pass over this stream's per-workspace directory.
    pub fn cleanup_stale(&self) -> RecoveryResult<CleanupReport> {
        cleanup_stale_directory(self.paths.directory()).map_err(Into::into)
    }
}

/// Cleans only generations proven stale by a readable manifest while holding each lock.
/// Active files, legacy files, malformed manifests, and locked streams are left intact.
pub fn cleanup_stale_directory(directory: &Path) -> io::Result<CleanupReport> {
    let mut report = CleanupReport::default();
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(report),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("manifest") {
            continue;
        }
        report.scanned += 1;
        let lock_path = path.with_extension("lock");
        let lock = match StreamLock::acquire(&lock_path) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                report.skipped += 1;
                continue;
            }
            Err(_) => {
                report.skipped += 1;
                continue;
            }
        };
        let manifest = match read_manifest(&path) {
            Ok(Some(manifest)) => manifest,
            Ok(None) | Err(_) => {
                report.skipped += 1;
                drop(lock);
                continue;
            }
        };
        let Some(prefix) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".manifest"))
        else {
            report.skipped += 1;
            drop(lock);
            continue;
        };
        let active = generation_name(prefix, manifest.active_generation());
        let active_path = directory.join(&active);
        if preserve_fallback(&active_path) {
            report.skipped += 1;
            drop(lock);
            continue;
        }
        let quarantined: Vec<String> = manifest
            .quarantined_generations()
            .iter()
            .map(|raw| generation_name(prefix, WalGeneration::new(*raw)))
            .collect();
        for candidate in generation_candidates(directory, prefix)? {
            if candidate.file_name().and_then(|name| name.to_str()) == Some(active.as_str()) {
                continue;
            }
            if quarantined.iter().any(|quarantined| {
                candidate.file_name().and_then(|name| name.to_str()) == Some(quarantined.as_str())
            }) {
                report.skipped += 1;
                continue;
            }
            if is_legacy(&candidate)? {
                report.skipped += 1;
                continue;
            }
            match fs::remove_file(&candidate) {
                Ok(()) => report.removed += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => report.skipped += 1,
            }
        }
        drop(lock);
    }
    Ok(report)
}

/// Returns whether a damaged active generation needs its fallback preserved.
fn preserve_fallback(path: &Path) -> bool {
    match fs::File::open(path) {
        Ok(file) => matches!(
            journal::scan_file_any(&file),
            Err(error) if journal::is_incomplete_header(&error)
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

fn generation_candidates(directory: &Path, prefix: &str) -> io::Result<Vec<PathBuf>> {
    let mut output = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if generation_name_for_file(prefix, name).is_some() {
            output.push(path);
        }
    }
    Ok(output)
}

fn generation_name(prefix: &str, generation: WalGeneration) -> String {
    format!("{prefix}.gen-{:016x}.wal", generation.raw())
}

fn generation_name_for_file(prefix: &str, name: &str) -> Option<WalGeneration> {
    let suffix = name
        .strip_prefix(prefix)?
        .strip_prefix(".gen-")?
        .strip_suffix(".wal")?;
    if suffix.len() != 16 || !suffix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(suffix, 16).ok().map(WalGeneration::new)
}

fn is_legacy(path: &Path) -> io::Result<bool> {
    use std::io::Read;
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let mut magic = [0_u8; 8];
    let count = file.read(&mut magic)?;
    Ok(count == magic.len() && &magic == b"KODEJ02\0")
}
