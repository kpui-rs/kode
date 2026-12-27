// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded local source loading for navigation targets not already open in the workspace.

use std::io::Read;
use std::path::PathBuf;

use crate::error::LspError;
use crate::sync::MAX_SYNC_BYTES;

/// Reads an unopened file target with a strict size cap; non-file URIs are never fetched.
pub(super) fn load_target_source(uri: &str) -> Result<String, LspError> {
    let path = file_uri_path(uri).ok_or_else(|| LspError::MissingDocumentText(uri.to_owned()))?;
    let file =
        std::fs::File::open(path).map_err(|_| LspError::MissingDocumentText(uri.to_owned()))?;
    let mut bytes = Vec::new();
    file.take(MAX_SYNC_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| LspError::MissingDocumentText(uri.to_owned()))?;
    if bytes.len() > MAX_SYNC_BYTES {
        return Err(LspError::MissingDocumentText(uri.to_owned()));
    }
    String::from_utf8(bytes).map_err(|_| LspError::MissingDocumentText(uri.to_owned()))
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
