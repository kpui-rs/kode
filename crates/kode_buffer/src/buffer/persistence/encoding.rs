// @author kongweiguang

//! Encoding, BOM, binary, and line-ending detection for disk documents.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use crate::buffer::mmap_paged::{self, FileFingerprint};
use crate::buffer::source::{BackingSource, FileSource, SliceSource};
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
}

/// Detects byte-order marks, UTF-8 validity, binary bytes, and dominant line ending.
pub(crate) fn detect_document(
    path: &Path,
    strategy: crate::BufferStrategy,
) -> std::io::Result<DetectedDocument> {
    let mut prefix = [0_u8; 4];
    let mut file = File::open(path)?;
    let prefix_len = file.read(&mut prefix)?;
    let bytes = &prefix[..prefix_len];
    let metadata = fs::metadata(path)?;
    let (encoding, bom_bytes, has_bom) = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        (TextEncoding::Utf8, 3_u64, true)
    } else if bytes.starts_with(&[0xff, 0xfe]) {
        (TextEncoding::Utf16Le, 2, true)
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        (TextEncoding::Utf16Be, 2, true)
    } else {
        (TextEncoding::Utf8, 0, false)
    };
    if encoding != TextEncoding::Utf8 {
        let raw = fs::read(path)?;
        let payload = raw.get(bom_bytes as usize..).unwrap_or_default();
        let words: Vec<u16> = payload
            .chunks_exact(2)
            .map(|pair| {
                if encoding == TextEncoding::Utf16Le {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            })
            .collect();
        let text = String::from_utf16_lossy(&words);
        return Ok(DetectedDocument {
            source: None,
            line_ending: dominant_line_ending(text.as_bytes()),
            text: Some(text),
            encoding,
            has_bom,
            binary_protected: payload.len() % 2 != 0,
            fingerprint: file_fingerprint(path, metadata.len())?,
        });
    }

    let (valid_text, has_nul, line_ending) = scan_utf8(path)?;
    if valid_text && !has_nul {
        let source: Arc<dyn BackingSource> = if strategy == crate::BufferStrategy::PagedReadOnlyMmap
        {
            mmap_paged::open_paged_source(path)?.0
        } else {
            Arc::new(FileSource::open(path)?)
        };
        let source: Arc<dyn BackingSource> = if bom_bytes == 0 {
            source
        } else {
            Arc::new(SliceSource::new(
                source,
                bom_bytes,
                metadata.len().saturating_sub(bom_bytes),
            )?)
        };
        return Ok(DetectedDocument {
            source: Some(source),
            text: None,
            encoding,
            line_ending,
            has_bom,
            binary_protected: false,
            fingerprint: file_fingerprint(path, metadata.len())?,
        });
    }
    let raw = fs::read(path)?;
    let payload = raw.get(bom_bytes as usize..).unwrap_or_default();
    Ok(DetectedDocument {
        source: None,
        text: Some(String::from_utf8_lossy(payload).into_owned()),
        encoding,
        line_ending,
        has_bom,
        binary_protected: true,
        fingerprint: file_fingerprint(path, metadata.len())?,
    })
}

fn scan_utf8(path: &Path) -> std::io::Result<(bool, bool, LineEnding)> {
    let mut file = File::open(path)?;
    let mut chunk = vec![0_u8; 64 * 1024];
    let mut carry = Vec::new();
    let mut counts = [0_u64; 3];
    let mut pending_cr = false;
    let mut has_nul = false;
    loop {
        let count = file.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        has_nul |= chunk[..count].contains(&0);
        let mut joined = Vec::with_capacity(carry.len() + count);
        joined.extend_from_slice(&carry);
        joined.extend_from_slice(&chunk[..count]);
        carry.clear();
        let valid_len = match std::str::from_utf8(&joined) {
            Ok(_) => joined.len(),
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => return Ok((false, has_nul, dominant_counts(counts))),
        };
        for byte in &joined[..valid_len] {
            if pending_cr {
                if *byte == b'\n' {
                    counts[1] += 1;
                    pending_cr = false;
                    continue;
                }
                counts[2] += 1;
                pending_cr = false;
            }
            match byte {
                b'\r' => pending_cr = true,
                b'\n' => counts[0] += 1,
                _ => {}
            }
        }
        carry.extend_from_slice(&joined[valid_len..]);
    }
    if !carry.is_empty() {
        return Ok((false, has_nul, dominant_counts(counts)));
    }
    if pending_cr {
        counts[2] += 1;
    }
    Ok((true, has_nul, dominant_counts(counts)))
}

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
    dominant_counts(counts)
}

fn dominant_counts(counts: [u64; 3]) -> LineEnding {
    if counts[1] >= counts[0] && counts[1] >= counts[2] && counts[1] > 0 {
        LineEnding::CrLf
    } else if counts[2] > counts[0] && counts[2] > 0 {
        LineEnding::Cr
    } else {
        LineEnding::Lf
    }
}

pub(crate) fn file_fingerprint(path: &Path, file_size: u64) -> std::io::Result<FileFingerprint> {
    let mut fingerprint = mmap_paged::open_source(path)?.1;
    fingerprint.file_size = file_size;
    Ok(fingerprint)
}
