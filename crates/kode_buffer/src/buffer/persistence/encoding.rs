// @author kongweiguang

//! Bounded encoding detection and immutable small-file capture.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use crate::buffer::mmap_paged::{self, FileFingerprint};
use crate::buffer::source::{BackingSource, SliceSource, SourceConsistencyPolicy};
use crate::buffer::{LineEnding, TextEncoding};

/// Detected file representation used when constructing a text buffer.
#[derive(Debug)]
pub(crate) struct DetectedDocument {
    pub(crate) source: Option<Arc<dyn BackingSource>>,
    pub(crate) text: Option<String>,
    pub(crate) encoding: TextEncoding,
    pub(crate) line_ending: LineEnding,
    pub(crate) has_bom: bool,
    pub(crate) binary_protected: bool,
    pub(crate) fingerprint: FileFingerprint,
    pub(crate) source_policy: SourceConsistencyPolicy,
}

/// Detects a file with an optional explicit live-source policy.
pub(crate) fn detect_document_with_policy(
    path: &Path,
    strategy: crate::BufferStrategy,
    requested_policy: Option<SourceConsistencyPolicy>,
) -> std::io::Result<DetectedDocument> {
    let file_len = fs::metadata(path)?.len();
    if strategy == crate::BufferStrategy::InMemoryPieceTable
        && requested_policy.is_none_or(|policy| policy == SourceConsistencyPolicy::OwnedMemory)
    {
        return capture_owned_memory(path, file_len);
    }
    open_positional_source(path, file_len, requested_policy)
}

/// Captures a small file into immutable memory and checks its identity before and after reading.
fn capture_owned_memory(path: &Path, file_len: u64) -> std::io::Result<DetectedDocument> {
    let before = file_fingerprint(path, file_len)?;
    let mut file = File::open(path)?;
    let mut raw = Vec::with_capacity(usize::try_from(file_len).map_err(|_| {
        std::io::Error::other("small source does not fit the current address space")
    })?);
    file.read_to_end(&mut raw)?;
    drop(file);
    let after = file_fingerprint(path, fs::metadata(path)?.len())?;
    if before != after || raw.len() as u64 != file_len {
        return Err(std::io::Error::other(
            "source changed while owned memory was captured",
        ));
    }
    let (encoding, bom_bytes, has_bom) = detect_bom(&raw[..raw.len().min(4)]);
    let payload = raw.get(bom_bytes as usize..).unwrap_or_default();
    let (text, binary_protected) = decode_small_payload(payload, encoding);
    let line_ending = dominant_line_ending(text.as_bytes());
    Ok(DetectedDocument {
        source: None,
        text: Some(text),
        encoding,
        line_ending,
        has_bom,
        binary_protected,
        fingerprint: after,
        source_policy: SourceConsistencyPolicy::OwnedMemory,
    })
}

/// Opens a positional source and inspects only a bounded prefix for large files.
fn open_positional_source(
    path: &Path,
    file_len: u64,
    requested_policy: Option<SourceConsistencyPolicy>,
) -> std::io::Result<DetectedDocument> {
    let (mut source, fingerprint) = match requested_policy {
        Some(policy) => mmap_paged::open_source_with_policy(path, policy)?,
        None => mmap_paged::open_source(path)?,
    };
    let prefix_len = file_len.min(64 * 1024 + 4) as usize;
    let mut prefix = vec![0_u8; prefix_len];
    read_source_exact(source.as_ref(), 0, &mut prefix)?;
    let (encoding, bom_bytes, has_bom) = detect_bom(&prefix[..prefix.len().min(4)]);
    let payload = prefix.get(bom_bytes as usize..).unwrap_or_default();
    let (sample_text, sample_invalid) = decode_prefix(payload, encoding);
    let has_nul = memchr::memchr(0, payload).is_some();
    let binary_protected = sample_invalid || has_nul || encoding != TextEncoding::Utf8;
    let line_ending = dominant_line_ending(sample_text.as_bytes());
    if bom_bytes > 0 {
        source = Arc::new(SliceSource::new(
            source,
            bom_bytes,
            file_len.saturating_sub(bom_bytes),
        )?);
    }
    Ok(DetectedDocument {
        source: Some(source.clone()),
        text: None,
        encoding,
        line_ending,
        has_bom,
        binary_protected,
        fingerprint,
        source_policy: source.consistency_policy(),
    })
}

/// Reads a bounded prefix completely through a source's positional API.
fn read_source_exact(
    source: &dyn BackingSource,
    offset: u64,
    destination: &mut [u8],
) -> std::io::Result<()> {
    let mut copied = 0;
    while copied < destination.len() {
        let count = source.read_at(offset + copied as u64, &mut destination[copied..])?;
        if count == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "source ended while reading its detection prefix",
            ));
        }
        copied += count;
    }
    Ok(())
}

/// Detects the supported byte-order marks in a short prefix.
fn detect_bom(prefix: &[u8]) -> (TextEncoding, u64, bool) {
    if prefix.starts_with(&[0xef, 0xbb, 0xbf]) {
        (TextEncoding::Utf8, 3, true)
    } else if prefix.starts_with(&[0xff, 0xfe]) {
        (TextEncoding::Utf16Le, 2, true)
    } else if prefix.starts_with(&[0xfe, 0xff]) {
        (TextEncoding::Utf16Be, 2, true)
    } else {
        (TextEncoding::Utf8, 0, false)
    }
}

/// Decodes a complete small payload and marks lossy or binary content protected.
fn decode_small_payload(payload: &[u8], encoding: TextEncoding) -> (String, bool) {
    match encoding {
        TextEncoding::Utf8 => match std::str::from_utf8(payload) {
            Ok(text) => (text.to_owned(), payload.contains(&0)),
            Err(_) => {
                let mut detector = chardetng::EncodingDetector::new();
                detector.feed(payload, true);
                let guessed = detector.guess(None, true);
                let (text, _, _had_errors) = guessed.decode(payload);
                (text.into_owned(), true)
            }
        },
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            let decoder = if encoding == TextEncoding::Utf16Le {
                encoding_rs::UTF_16LE
            } else {
                encoding_rs::UTF_16BE
            };
            let (text, had_errors) = decoder.decode_without_bom_handling(payload);
            (
                text.into_owned(),
                had_errors || !payload.len().is_multiple_of(2),
            )
        }
    }
}

/// Decodes a bounded prefix while allowing a UTF-8 scalar to continue past its end.
fn decode_prefix(payload: &[u8], encoding: TextEncoding) -> (String, bool) {
    match encoding {
        TextEncoding::Utf8 => match std::str::from_utf8(payload) {
            Ok(text) => (text.to_owned(), false),
            Err(error) if error.error_len().is_none() => {
                let prefix = &payload[..error.valid_up_to()];
                (String::from_utf8_lossy(prefix).into_owned(), false)
            }
            Err(_) => {
                let mut detector = chardetng::EncodingDetector::new();
                detector.feed(payload, false);
                let guessed = detector.guess(None, false);
                let (text, _, _) = guessed.decode(payload);
                (text.into_owned(), true)
            }
        },
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            let decoder = if encoding == TextEncoding::Utf16Le {
                encoding_rs::UTF_16LE
            } else {
                encoding_rs::UTF_16BE
            };
            let even_len = payload.len() & !1;
            let (text, _) = decoder.decode_without_bom_handling(&payload[..even_len]);
            (text.into_owned(), false)
        }
    }
}

/// Returns the dominant line ending in the available source prefix.
fn dominant_line_ending(bytes: &[u8]) -> LineEnding {
    let mut counts = [0_u64; 3];
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\r' if bytes.get(at + 1) == Some(&b'\n') => {
                counts[1] += 1;
                at += 2;
            }
            b'\r' => {
                counts[2] += 1;
                at += 1;
            }
            b'\n' => {
                counts[0] += 1;
                at += 1;
            }
            _ => at += 1,
        }
    }
    if counts[1] >= counts[0] && counts[1] >= counts[2] && counts[1] > 0 {
        LineEnding::CrLf
    } else if counts[2] > counts[0] && counts[2] > 0 {
        LineEnding::Cr
    } else {
        LineEnding::Lf
    }
}

/// Returns the platform file fingerprint used to verify source capture.
pub(crate) fn file_fingerprint(path: &Path, file_size: u64) -> std::io::Result<FileFingerprint> {
    let mut fingerprint = mmap_paged::open_source(path)?.1;
    fingerprint.file_size = file_size;
    Ok(fingerprint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_prefix_detection_accepts_a_scalar_split_at_the_sample_end() {
        let (text, invalid) = decode_prefix(&[b'a', 0xf0, 0x9f], TextEncoding::Utf8);
        assert_eq!(text, "a");
        assert!(!invalid);
    }
}
