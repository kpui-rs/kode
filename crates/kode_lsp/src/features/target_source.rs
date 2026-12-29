// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded local source loading for navigation targets and closed `WorkspaceEdit` files.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::LspError;
use crate::sync::MAX_SYNC_BYTES;

/// Loaded unopened file contents paired with its raw-byte fingerprint for optimistic concurrency.
pub(super) struct DiskSource {
    pub(super) text: String,
    pub(super) fingerprint: u64,
    pub(super) byte_len: usize,
}

/// Reads an unopened file target with a strict size cap; non-file URIs are never fetched.
pub(super) fn load_target_source(uri: &str) -> Result<String, LspError> {
    load_workspace_target_source(uri, &[]).map(|loaded| loaded.text)
}

/// Reads a closed `file://` target within `workspace_roots` (when non-empty) as strict UTF-8.
///
/// Canonicalizes both root directories and the target file path so `..` segments or symlinks
/// cannot escape the configured workspace boundary.
pub(super) fn load_workspace_target_source(
    uri: &str,
    workspace_roots: &[PathBuf],
) -> Result<DiskSource, LspError> {
    let path = file_uri_path(uri).ok_or_else(|| LspError::MissingDocumentText(uri.to_owned()))?;
    let canonical = path
        .canonicalize()
        .map_err(|_| LspError::MissingDocumentText(uri.to_owned()))?;
    if !workspace_roots.is_empty() && !is_within_workspace(&canonical, workspace_roots) {
        return Err(LspError::Protocol(format!(
            "workspace edit target escapes workspace root: {uri}"
        )));
    }
    let file =
        std::fs::File::open(&canonical).map_err(|_| LspError::MissingDocumentText(uri.to_owned()))?;
    let mut bytes = Vec::new();
    file.take(MAX_SYNC_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| LspError::MissingDocumentText(uri.to_owned()))?;
    if bytes.len() > MAX_SYNC_BYTES {
        return Err(LspError::MissingDocumentText(uri.to_owned()));
    }
    let byte_len = bytes.len();
    let fingerprint = fnv1a_64(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| LspError::MissingDocumentText(uri.to_owned()))?;
    Ok(DiskSource {
        text,
        fingerprint,
        byte_len,
    })
}

/// Checks whether a canonicalized path lies inside any canonicalized workspace root.
fn is_within_workspace(canonical_target: &Path, workspace_roots: &[PathBuf]) -> bool {
    workspace_roots.iter().any(|root| {
        root.canonicalize()
            .is_ok_and(|canonical_root| canonical_target.starts_with(&canonical_root))
    })
}

/// Computes a deterministic 64-bit FNV-1a fingerprint over raw on-disk bytes.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Decodes a local file URI without accepting other protocols or malformed escapes.
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    let raw = if let Some(local) = raw.strip_prefix("localhost/") {
        format!("/{local}")
    } else if raw.starts_with('/') {
        raw.to_owned()
    } else {
        return None;
    };
    let mut bytes = Vec::with_capacity(raw.len());
    let input = raw.as_bytes();
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' {
            let digits = std::str::from_utf8(input.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(digits, 16).ok()?);
            i += 3;
        } else {
            bytes.push(input[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8(bytes).ok()?;
    if decoded.contains('\0') {
        return None;
    }
    #[cfg(windows)]
    let decoded = if decoded.as_bytes().get(2) == Some(&b':') {
        decoded[1..].to_owned()
    } else {
        decoded
    };
    Some(PathBuf::from(decoded))
}
