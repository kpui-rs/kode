// @author kongweiguang
#![deny(unsafe_code)]

//! Encoding detection, bounded capture, and canonical text codec selection.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use crate::buffer::mmap_paged::{self, FileFingerprint};
use crate::buffer::piece_table::PieceTable;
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

/// Encoding and protection decisions made from one bounded byte prefix.
#[derive(Clone, Copy, Debug)]
struct EncodingDetection {
    encoding: TextEncoding,
    has_bom: bool,
    bom_bytes: u64,
    binary_protected: bool,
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

/// Routes owned captures and positional sources through one size/policy decision.
fn detect_document(
    path: &Path,
    strategy: crate::BufferStrategy,
    requested_policy: Option<SourceConsistencyPolicy>,
    requested_encoding: Option<TextEncoding>,
) -> std::io::Result<DetectedDocument> {
    let file_len = fs::metadata(path)?.len();
    let wants_owned = requested_policy
        .is_some_and(|policy| policy == SourceConsistencyPolicy::OwnedMemory)
        || (strategy == crate::BufferStrategy::InMemoryPieceTable && requested_policy.is_none());
    if wants_owned {
        capture_owned_memory(path, file_len, requested_encoding)
    } else {
        open_positional_source(path, file_len, requested_policy, requested_encoding)
    }
}

/// Captures a complete file into immutable memory and checks identity before and after reading.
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
    detected_from_raw(raw, after, requested_encoding)
}

/// Builds an owned document from complete bytes using BOM-first detection.
fn detected_from_raw(
    raw: Vec<u8>,
    fingerprint: FileFingerprint,
    requested_encoding: Option<TextEncoding>,
) -> std::io::Result<DetectedDocument> {
    let detection = detect_encoding(&raw, true, requested_encoding);
    let payload = raw.get(detection.bom_bytes as usize..).unwrap_or_default();
    let (text, had_errors) = decode_sample(payload, detection.encoding, true);
    let binary_protected = detection.binary_protected || had_errors;
    let line_ending = dominant_line_ending(text.as_bytes());
    Ok(DetectedDocument {
        source: None,
        text: Some(text),
        encoding: detection.encoding,
        line_ending,
        has_bom: detection.has_bom,
        binary_protected,
        fingerprint,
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
    let complete = prefix_len as u64 == file_len;
    let detection = detect_encoding(&prefix, complete, requested_encoding);
    if detection.encoding != TextEncoding::Utf8 {
        let mut captured = capture_owned_memory(path, file_len, requested_encoding)?;
        if let Some(policy) = requested_policy {
            captured.source_policy = policy;
        }
        return Ok(captured);
    }
    let payload = prefix
        .get(detection.bom_bytes as usize..)
        .unwrap_or_default();
    let (sample_text, sample_invalid) = decode_sample(payload, detection.encoding, complete);
    let binary_protected = detection.binary_protected || sample_invalid;
    let line_ending = dominant_line_ending(sample_text.as_bytes());
    if detection.bom_bytes > 0 {
        source = Arc::new(SliceSource::new(
            source,
            detection.bom_bytes,
            file_len.saturating_sub(detection.bom_bytes),
        )?);
    }
    let source_policy = source.consistency_policy();
    Ok(DetectedDocument {
        source: Some(source),
        text: None,
        encoding: detection.encoding,
        line_ending,
        has_bom: detection.has_bom,
        binary_protected,
        fingerprint,
        source_policy,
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

/// Applies the strict order: BOM, requested encoding, UTF-16/UTF-8 sampling, legacy, NUL.
fn detect_encoding(
    prefix: &[u8],
    complete: bool,
    requested: Option<TextEncoding>,
) -> EncodingDetection {
    let (bom_encoding, bom_bytes, has_bom) = detect_bom(prefix);
    if has_bom {
        let payload = prefix.get(bom_bytes as usize..).unwrap_or_default();
        let binary_protected = match bom_encoding {
            TextEncoding::Utf8 => {
                !sample_valid(payload, bom_encoding, complete) || payload.contains(&0)
            }
            TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
                !sample_valid(payload, bom_encoding, complete)
            }
            _ => false,
        };
        return EncodingDetection {
            encoding: bom_encoding,
            has_bom,
            bom_bytes,
            binary_protected,
        };
    }
    if let Some(encoding) = requested {
        let binary_protected = match encoding {
            TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
                !sample_valid(prefix, encoding, complete)
            }
            _ => !sample_valid(prefix, encoding, complete) || prefix.contains(&0),
        };
        return EncodingDetection {
            encoding,
            has_bom: false,
            bom_bytes: 0,
            binary_protected,
        };
    }
    if let Some(encoding) = detect_utf16_without_bom(prefix) {
        return EncodingDetection {
            encoding,
            has_bom: false,
            bom_bytes: 0,
            binary_protected: !sample_valid(prefix, encoding, complete),
        };
    }
    if sample_valid(prefix, TextEncoding::Utf8, complete) {
        return EncodingDetection {
            encoding: TextEncoding::Utf8,
            has_bom: false,
            bom_bytes: 0,
            binary_protected: prefix.contains(&0),
        };
    }
    let encoding = detect_legacy_encoding(prefix, complete);
    let binary_protected = encoding == TextEncoding::Utf8
        || !sample_valid(prefix, encoding, complete)
        || prefix.contains(&0);
    EncodingDetection {
        encoding,
        has_bom: false,
        bom_bytes: 0,
        binary_protected,
    }
}

/// Detects UTF BOMs and leaves BOM-free files for sampling and legacy detection.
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

/// Recognizes ASCII-heavy UTF-16 without a BOM before NUL bytes can mark it binary.
fn detect_utf16_without_bom(prefix: &[u8]) -> Option<TextEncoding> {
    let sample_len = prefix.len().min(4096) & !1;
    if sample_len < 4 {
        return None;
    }
    let sample = &prefix[..sample_len];
    let little = utf16_ascii_score(sample, TextEncoding::Utf16Le);
    let big = utf16_ascii_score(sample, TextEncoding::Utf16Be);
    if little >= 4 && little > big {
        Some(TextEncoding::Utf16Le)
    } else if big >= 4 && big > little {
        Some(TextEncoding::Utf16Be)
    } else {
        None
    }
}

/// Scores printable UTF-16 text with the expected zero byte beside ASCII units.
fn utf16_ascii_score(bytes: &[u8], encoding: TextEncoding) -> usize {
    let (text, had_errors) = decode_sample(bytes, encoding, false);
    if had_errors || has_forbidden_control(&text) {
        return 0;
    }
    let mut score = 0_usize;
    for pair in bytes.chunks_exact(2) {
        let ascii_with_zero_side = match encoding {
            TextEncoding::Utf16Le => pair[1] == 0 && pair[0] != 0,
            TextEncoding::Utf16Be => pair[0] == 0 && pair[1] != 0,
            _ => false,
        };
        if ascii_with_zero_side {
            score += 2;
        }
    }
    score
}

/// Chooses a supported legacy code page when a BOM-free prefix is not valid UTF-8.
fn detect_legacy_encoding(payload: &[u8], complete: bool) -> TextEncoding {
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(payload, complete);
    let guessed = match detector.guess(None, true).name() {
        "GBK" => TextEncoding::Gbk,
        "GB18030" => TextEncoding::Gb18030,
        "Shift_JIS" => TextEncoding::ShiftJis,
        _ => TextEncoding::Utf8,
    };
    if guessed != TextEncoding::ShiftJis
        && has_gb18030_four_byte_sequence(payload)
        && legacy_plausible(payload, TextEncoding::Gb18030, complete)
    {
        return TextEncoding::Gb18030;
    }
    if guessed != TextEncoding::Utf8 && legacy_plausible(payload, guessed, complete) {
        return guessed;
    }
    for candidate in [
        TextEncoding::Gb18030,
        TextEncoding::Gbk,
        TextEncoding::ShiftJis,
    ] {
        if candidate != guessed && legacy_plausible(payload, candidate, complete) {
            return candidate;
        }
    }
    guessed
}

/// Returns whether the payload contains a four-byte GB18030-only sequence.
fn has_gb18030_four_byte_sequence(payload: &[u8]) -> bool {
    payload.windows(4).any(|window| {
        (0x81..=0xfe).contains(&window[0])
            && (0x30..=0x39).contains(&window[1])
            && (0x81..=0xfe).contains(&window[2])
            && (0x30..=0x39).contains(&window[3])
    })
}

/// Returns whether a legacy decode is complete and free of binary control bytes.
fn legacy_plausible(payload: &[u8], encoding: TextEncoding, complete: bool) -> bool {
    let (text, had_errors) = decode_sample(payload, encoding, complete);
    !had_errors && !has_forbidden_control(&text)
}

/// Returns whether decoded text contains NUL or disallowed control characters.
fn has_forbidden_control(text: &str) -> bool {
    text.chars().any(|character| {
        character == '\0' || (character.is_control() && !matches!(character, '\t' | '\n' | '\r'))
    })
}

/// Returns whether one bounded sample decodes cleanly without binary control characters.
fn sample_valid(payload: &[u8], encoding: TextEncoding, complete: bool) -> bool {
    let (text, had_errors) = decode_sample(payload, encoding, complete);
    !had_errors && !has_forbidden_control(&text)
}

/// Decodes a complete payload or a bounded prefix while allowing a split trailing unit.
fn decode_sample(payload: &[u8], encoding: TextEncoding, complete: bool) -> (String, bool) {
    match encoding {
        TextEncoding::Utf8 => match std::str::from_utf8(payload) {
            Ok(text) => (text.to_owned(), false),
            Err(error) if !complete && error.error_len().is_none() => {
                let valid = &payload[..error.valid_up_to()];
                (String::from_utf8_lossy(valid).into_owned(), false)
            }
            Err(_) => (String::from_utf8_lossy(payload).into_owned(), true),
        },
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            if complete && !payload.len().is_multiple_of(2) {
                return (String::new(), true);
            }
            let even_len = payload.len() & !1;
            let (text, had_errors) =
                legacy_decoder(encoding).decode_without_bom_handling(&payload[..even_len]);
            (text.into_owned(), had_errors)
        }
        _ => {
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

/// Decodes one verified baseline handle without reopening a path.
pub(crate) fn table_from_verified_handle(file: &File) -> std::io::Result<PieceTable> {
    let length = file.metadata()?.len();
    let prefix_len = usize::try_from(length.min(64 * 1024 + 4))
        .map_err(|_| std::io::Error::other("prefix exceeds address space"))?;
    let mut probe = file.try_clone()?;
    probe.seek(SeekFrom::Start(0))?;
    let mut prefix = vec![0_u8; prefix_len];
    if prefix_len > 0 {
        probe.read_exact(&mut prefix)?;
    }
    let detection = detect_encoding(&prefix, prefix_len as u64 == length, None);
    super::save::table_from_handle(file, detection.encoding, detection.has_bom)
}

/// Returns the platform file fingerprint used to verify source capture.
pub(crate) fn file_fingerprint(path: &Path, file_size: u64) -> std::io::Result<FileFingerprint> {
    let mut fingerprint = crate::buffer::mmap_win32::fingerprint(path)?;
    fingerprint.file_size = file_size;
    Ok(fingerprint)
}

#[cfg(test)]
#[path = "encoding_tests.rs"]
mod tests;
