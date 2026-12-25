// @author kongweiguang
#![deny(unsafe_code)]

//! Lossless UTF-8 byte <-> LSP UTF-16 conversion and Windows drive-letter URI canonicalization.

use std::path::Path;

use crate::position::{PositionCodec, PositionEncodingKind};
use crate::protocol::LspPosition;

/// Canonicalizes a `file://` URI so Windows drive-letter casing and percent-encoding match.
///
/// Normalizes `file:///c:/...`, `file:///c%3A/...`, and backslash paths into `file:///C:/...`.
#[must_use]
pub fn canonicalize_file_uri(uri: &str) -> String {
    let Some(rest) = uri.strip_prefix("file://") else {
        return uri.to_owned();
    };
    let mut path = rest.replace('\\', "/");
    if let Some(after_slash) = path.strip_prefix('/') {
        let bytes = after_slash.as_bytes();
        // Handle `c:/...` or `c%3A/...` / `c%3a/...`.
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() {
            let drive = (bytes[0] as char).to_ascii_uppercase();
            if bytes.get(1) == Some(&b':') {
                path = format!("/{drive}:{}", &after_slash[2..]);
            } else if after_slash.len() >= 4
                && after_slash[1..4].eq_ignore_ascii_case("%3a")
            {
                path = format!("/{drive}:{}", &after_slash[4..]);
            }
        }
    }
    while path.contains("//") {
        path = path.replace("//", "/");
    }
    format!("file://{path}")
}

/// Converts a filesystem path into a canonical `file://` URI with uppercase Windows drive letter.
#[must_use]
pub fn path_to_canonical_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let stripped = raw.strip_prefix("//?/").unwrap_or(&raw);
    let uri = if stripped.starts_with('/') {
        format!("file://{stripped}")
    } else {
        format!("file:///{stripped}")
    };
    canonicalize_file_uri(&uri)
}

/// Lossless UTF-8 byte offset <-> LSP UTF-16 code unit codec with safe CRLF and clamping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LspCodec {
    inner: PositionCodec,
}

impl Default for LspCodec {
    fn default() -> Self {
        Self::utf16()
    }
}

impl LspCodec {
    /// Creates a standard LSP UTF-16 codec.
    #[must_use]
    pub const fn utf16() -> Self {
        Self {
            inner: PositionCodec::new(PositionEncodingKind::Utf16),
        }
    }

    /// Converts a UTF-8 byte column within `line_text` into UTF-16 code units (clamped safely).
    #[must_use]
    pub fn utf8_to_utf16(line_text: &str, utf8_col: usize) -> u64 {
        let mut clamped = utf8_col.min(line_text.len());
        while clamped > 0 && !line_text.is_char_boundary(clamped) {
            clamped -= 1;
        }
        line_text[..clamped]
            .chars()
            .map(|ch| ch.len_utf16() as u64)
            .sum()
    }

    /// Converts an LSP UTF-16 column within `line_text` into a valid UTF-8 byte boundary.
    ///
    /// Out-of-range columns clamp cleanly to `line_text.len()`; mid-surrogate columns snap down.
    #[must_use]
    pub fn utf16_to_utf8(line_text: &str, utf16_col: u64) -> usize {
        let mut units = 0_u64;
        for (byte_idx, ch) in line_text.char_indices() {
            if units >= utf16_col {
                return byte_idx;
            }
            let next_units = units.saturating_add(ch.len_utf16() as u64);
            if next_units > utf16_col {
                return byte_idx;
            }
            units = next_units;
        }
        line_text.len()
    }

    /// Converts an absolute UTF-8 byte offset in `text` into an LSP UTF-16 [`LspPosition`].
    #[must_use]
    pub fn byte_offset_to_lsp_pos(self, text: &str, byte_offset: usize) -> LspPosition {
        let mut clamped = byte_offset.min(text.len());
        while clamped > 0 && !text.is_char_boundary(clamped) {
            clamped -= 1;
        }
        let mut line = 0_u64;
        let mut line_start = 0_usize;
        let bytes = text.as_bytes();
        let mut idx = 0_usize;
        while idx < clamped {
            match bytes[idx] {
                b'\r' => {
                    if idx + 1 < bytes.len() && bytes[idx + 1] == b'\n' {
                        if idx + 1 == clamped {
                            // Position sits between CR and LF; anchor at end of current line.
                            let col = Self::utf8_to_utf16(&text[line_start..idx], idx - line_start);
                            return LspPosition {
                                line,
                                character: col,
                            };
                        }
                        idx += 2;
                    } else {
                        idx += 1;
                    }
                    line = line.saturating_add(1);
                    line_start = idx;
                }
                b'\n' => {
                    idx += 1;
                    line = line.saturating_add(1);
                    line_start = idx;
                }
                _ => idx += 1,
            }
        }
        let line_slice = &text[line_start..clamped];
        let character = Self::utf8_to_utf16(line_slice, line_slice.len());
        LspPosition { line, character }
    }

    /// Converts an LSP UTF-16 [`LspPosition`] into a valid absolute UTF-8 byte offset in `text`.
    #[must_use]
    pub fn lsp_pos_to_byte_offset(self, text: &str, pos: LspPosition) -> usize {
        let mut cur_line = 0_u64;
        let mut line_start = 0_usize;
        let bytes = text.as_bytes();
        let mut idx = 0_usize;
        while idx <= bytes.len() {
            let at_eol = idx == bytes.len() || bytes[idx] == b'\n' || bytes[idx] == b'\r';
            if at_eol {
                if cur_line == pos.line {
                    let line_slice = &text[line_start..idx];
                    return line_start + Self::utf16_to_utf8(line_slice, pos.character);
                }
                if idx == bytes.len() {
                    return text.len();
                }
                if bytes[idx] == b'\r' && bytes.get(idx + 1) == Some(&b'\n') {
                    idx += 2;
                } else {
                    idx += 1;
                }
                cur_line = cur_line.saturating_add(1);
                line_start = idx;
            } else {
                idx += 1;
            }
        }
        text.len()
    }

    /// Exposes the underlying [`PositionCodec`] for protocol negotiation callers.
    #[must_use]
    pub const fn position_codec(self) -> PositionCodec {
        self.inner
    }
}
