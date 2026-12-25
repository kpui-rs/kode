// @author kongweiguang
#![deny(unsafe_code)]

//! Encoding detection, BOM handling, and line-ending normalization round-trip helpers.

use super::SaveReloadError;
use crate::buffer::{LineEnding, TextEncoding, normalize_line_endings};

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const UTF16_LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF16_BE_BOM: &[u8] = &[0xFE, 0xFF];

/// Persisted text encoding, BOM flag, and dominant line-ending configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodingSpec {
    /// Character encoding (`Utf8`, `Utf16Le`, `Utf16Be`, `Gbk`, `Gb18030`, `ShiftJis`).
    pub encoding: TextEncoding,
    /// Whether a byte-order mark prefix is preserved on save.
    pub has_bom: bool,
    /// Line terminator written during save.
    pub line_ending: LineEnding,
}

impl Default for EncodingSpec {
    /// Returns UTF-8 without BOM using LF line endings.
    fn default() -> Self {
        Self {
            encoding: TextEncoding::Utf8,
            has_bom: false,
            line_ending: LineEnding::Lf,
        }
    }
}

/// Detects BOM-marked UTF-8 / UTF-16 encodings, defaulting to UTF-8 without BOM.
#[must_use]
pub fn detect_encoding(bytes: &[u8]) -> (TextEncoding, bool) {
    if bytes.starts_with(UTF8_BOM) {
        (TextEncoding::Utf8, true)
    } else if bytes.starts_with(UTF16_LE_BOM) {
        (TextEncoding::Utf16Le, true)
    } else if bytes.starts_with(UTF16_BE_BOM) {
        (TextEncoding::Utf16Be, true)
    } else {
        (TextEncoding::Utf8, false)
    }
}

/// Detects the dominant line terminator inside decoded UTF-8 text.
#[must_use]
pub fn detect_line_ending(text: &str) -> LineEnding {
    let mut crlf = 0_usize;
    let mut lf = 0_usize;
    let mut cr = 0_usize;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                crlf += 1;
                i += 2;
            }
            b'\r' => {
                cr += 1;
                i += 1;
            }
            b'\n' => {
                lf += 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    if crlf >= lf && crlf >= cr && crlf > 0 {
        LineEnding::CrLf
    } else if cr > lf && cr > 0 {
        LineEnding::Cr
    } else {
        LineEnding::Lf
    }
}

/// Encodes normalized UTF-8 text into raw file bytes matching `spec`.
pub fn encode_text(text: &str, spec: EncodingSpec) -> Result<Vec<u8>, SaveReloadError> {
    let normalized = normalize_line_endings(text, spec.line_ending);
    match spec.encoding {
        TextEncoding::Utf8 => {
            let mut out = Vec::with_capacity(
                normalized.len() + if spec.has_bom { UTF8_BOM.len() } else { 0 },
            );
            if spec.has_bom {
                out.extend_from_slice(UTF8_BOM);
            }
            out.extend_from_slice(normalized.as_bytes());
            Ok(out)
        }
        TextEncoding::Utf16Le => {
            let mut out = Vec::with_capacity(normalized.len() * 2 + 2);
            if spec.has_bom {
                out.extend_from_slice(UTF16_LE_BOM);
            }
            for unit in normalized.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            Ok(out)
        }
        TextEncoding::Utf16Be => {
            let mut out = Vec::with_capacity(normalized.len() * 2 + 2);
            if spec.has_bom {
                out.extend_from_slice(UTF16_BE_BOM);
            }
            for unit in normalized.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            Ok(out)
        }
        TextEncoding::Gbk | TextEncoding::Gb18030 => {
            let (cow, _, _) = encoding_rs::GB18030.encode(&normalized);
            Ok(cow.into_owned())
        }
        TextEncoding::ShiftJis => {
            let (cow, _, _) = encoding_rs::SHIFT_JIS.encode(&normalized);
            Ok(cow.into_owned())
        }
    }
}

/// Decodes raw file bytes using an optional forced encoding or BOM auto-detection.
pub fn decode_bytes(
    bytes: &[u8],
    forced: Option<(TextEncoding, bool)>,
) -> Result<(String, EncodingSpec), SaveReloadError> {
    let (encoding, has_bom) = forced.unwrap_or_else(|| detect_encoding(bytes));
    let payload = strip_matching_bom(bytes, encoding, has_bom);
    let text = match encoding {
        TextEncoding::Utf8 => std::str::from_utf8(payload)
            .map(str::to_owned)
            .map_err(|_| SaveReloadError::InvalidEncoding("invalid UTF-8 byte sequence"))?,
        TextEncoding::Utf16Le => decode_utf16(payload, false)?,
        TextEncoding::Utf16Be => decode_utf16(payload, true)?,
        TextEncoding::Gbk | TextEncoding::Gb18030 => {
            let (cow, _, had_errors) = encoding_rs::GB18030.decode(payload);
            if had_errors {
                return Err(SaveReloadError::InvalidEncoding("invalid GB18030 sequence"));
            }
            cow.into_owned()
        }
        TextEncoding::ShiftJis => {
            let (cow, _, had_errors) = encoding_rs::SHIFT_JIS.decode(payload);
            if had_errors {
                return Err(SaveReloadError::InvalidEncoding("invalid Shift-JIS sequence"));
            }
            cow.into_owned()
        }
    };
    let line_ending = detect_line_ending(&text);
    Ok((
        text,
        EncodingSpec {
            encoding,
            has_bom,
            line_ending,
        },
    ))
}

fn strip_matching_bom(bytes: &[u8], encoding: TextEncoding, has_bom: bool) -> &[u8] {
    if !has_bom {
        return bytes;
    }
    match encoding {
        TextEncoding::Utf8 => bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes),
        TextEncoding::Utf16Le => bytes.strip_prefix(UTF16_LE_BOM).unwrap_or(bytes),
        TextEncoding::Utf16Be => bytes.strip_prefix(UTF16_BE_BOM).unwrap_or(bytes),
        _ => bytes,
    }
}

fn decode_utf16(payload: &[u8], big_endian: bool) -> Result<String, SaveReloadError> {
    if !payload.len().is_multiple_of(2) {
        return Err(SaveReloadError::InvalidEncoding(
            "UTF-16 payload has odd byte length",
        ));
    }
    let units: Vec<u16> = payload
        .chunks_exact(2)
        .map(|pair| {
            if big_endian {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16(&units)
        .map_err(|_| SaveReloadError::InvalidEncoding("unpaired UTF-16 surrogate"))
}
