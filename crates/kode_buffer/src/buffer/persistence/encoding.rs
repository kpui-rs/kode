// @author kongweiguang

//! Encoding detection, bounded capture, and canonical text codec selection.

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
    detect_document(path, strategy, requested_policy, None)
}

/// Detects a file while honoring an explicit encoding selected by the caller.
pub(crate) fn detect_document_with_encoding(
    path: &Path,
    strategy: crate::BufferStrategy,
    encoding: TextEncoding,
) -> std::io::Result<DetectedDocument> {
    detect_document(path, strategy, None, Some(encoding))
}

/// Routes small files through owned decoding and large files through bounded prefix inspection.
fn detect_document(
    path: &Path,
    strategy: crate::BufferStrategy,
    requested_policy: Option<SourceConsistencyPolicy>,
    requested_encoding: Option<TextEncoding>,
) -> std::io::Result<DetectedDocument> {
    let file_len = fs::metadata(path)?.len();
    if strategy == crate::BufferStrategy::InMemoryPieceTable
        && requested_policy.is_none_or(|policy| policy == SourceConsistencyPolicy::OwnedMemory)
    {
        return capture_owned_memory(path, file_len, requested_encoding);
    }
    open_positional_source(path, file_len, requested_policy, requested_encoding)
}

/// Captures a small file into immutable memory and checks its identity before and after reading.
fn capture_owned_memory(
    path: &Path,
    file_len: u64,
    requested_encoding: Option<TextEncoding>,
) -> std::io::Result<DetectedDocument> {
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
    let (bom_encoding, bom_bytes, has_bom) = detect_bom(&raw[..raw.len().min(4)]);
    let payload = raw.get(bom_bytes as usize..).unwrap_or_default();
    let encoding = requested_encoding.unwrap_or_else(|| {
        if has_bom {
            bom_encoding
        } else {
            detect_legacy_encoding(payload)
        }
    });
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
    requested_encoding: Option<TextEncoding>,
) -> std::io::Result<DetectedDocument> {
    let (mut source, fingerprint) = match requested_policy {
        Some(policy) => mmap_paged::open_source_with_policy(path, policy)?,
        None => mmap_paged::open_source(path)?,
    };
    let prefix_len = file_len.min(64 * 1024 + 4) as usize;
    let mut prefix = vec![0_u8; prefix_len];
    read_source_exact(source.as_ref(), 0, &mut prefix)?;
    let (bom_encoding, bom_bytes, has_bom) = detect_bom(&prefix[..prefix.len().min(4)]);
    let payload = prefix.get(bom_bytes as usize..).unwrap_or_default();
    let encoding = requested_encoding.unwrap_or_else(|| {
        if has_bom {
            bom_encoding
        } else {
            detect_legacy_encoding(payload)
        }
    });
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

/// Detects UTF BOMs and leaves BOM-free files for UTF-8 or legacy detection.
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

/// Chooses the supported legacy code page when a BOM-free prefix is not valid UTF-8.
fn detect_legacy_encoding(payload: &[u8]) -> TextEncoding {
    if std::str::from_utf8(payload).is_ok() {
        return TextEncoding::Utf8;
    }
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(payload, payload.len() < 64 * 1024);
    match detector.guess(None, true).name() {
        "GBK" => TextEncoding::Gbk,
        "GB18030" => TextEncoding::Gb18030,
        "Shift_JIS" => TextEncoding::ShiftJis,
        _ => TextEncoding::Utf8,
    }
}

/// Decodes a complete owned file and marks binary or malformed data as protected.
fn decode_small_payload(payload: &[u8], encoding: TextEncoding) -> (String, bool) {
    match encoding {
        TextEncoding::Utf8 => match std::str::from_utf8(payload) {
            Ok(text) => (text.to_owned(), payload.contains(&0)),
            Err(_) => (String::from_utf8_lossy(payload).into_owned(), true),
        },
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            let decoder = legacy_decoder(encoding);
            let (text, had_errors) = decoder.decode_without_bom_handling(payload);
            (
                text.into_owned(),
                had_errors || !payload.len().is_multiple_of(2),
            )
        }
        TextEncoding::Gbk | TextEncoding::Gb18030 | TextEncoding::ShiftJis => {
            let (text, had_errors) = legacy_decoder(encoding).decode_without_bom_handling(payload);
            (text.into_owned(), had_errors || payload.contains(&0))
        }
    }
}

/// Decodes a bounded large-file prefix while allowing a final multibyte unit to continue later.
fn decode_prefix(payload: &[u8], encoding: TextEncoding) -> (String, bool) {
    match encoding {
        TextEncoding::Utf8 => match std::str::from_utf8(payload) {
            Ok(text) => (text.to_owned(), false),
            Err(error) if error.error_len().is_none() => {
                let prefix = &payload[..error.valid_up_to()];
                (String::from_utf8_lossy(prefix).into_owned(), false)
            }
            Err(_) => (String::from_utf8_lossy(payload).into_owned(), true),
        },
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            let even_len = payload.len() & !1;
            let (text, had_errors) =
                legacy_decoder(encoding).decode_without_bom_handling(&payload[..even_len]);
            (text.into_owned(), had_errors)
        }
        TextEncoding::Gbk | TextEncoding::Gb18030 | TextEncoding::ShiftJis => {
            let (text, had_errors) = legacy_decoder(encoding).decode_without_bom_handling(payload);
            (text.into_owned(), had_errors)
        }
    }
}

/// Selects the decoder paired with a supported persistent encoding.
fn legacy_decoder(encoding: TextEncoding) -> &'static encoding_rs::Encoding {
    match encoding {
        TextEncoding::Utf8 => encoding_rs::UTF_8,
        TextEncoding::Utf16Le => encoding_rs::UTF_16LE,
        TextEncoding::Utf16Be => encoding_rs::UTF_16BE,
        TextEncoding::Gbk => encoding_rs::GBK,
        TextEncoding::Gb18030 => encoding_rs::GB18030,
        TextEncoding::ShiftJis => encoding_rs::SHIFT_JIS,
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

    #[test]
    fn legacy_encoding_detector_keeps_gb_and_shift_jis_families() {
        let (gbk, _, _) = encoding_rs::GBK.encode("中文\r\nsecond\n");
        let shift_text = "日本語の文章を確認します。".repeat(40);
        let (shift_jis, _, _) = encoding_rs::SHIFT_JIS.encode(&shift_text);
        assert_eq!(detect_legacy_encoding(&gbk), TextEncoding::Gbk);
        assert_eq!(detect_legacy_encoding(&shift_jis), TextEncoding::ShiftJis);
    }
}
