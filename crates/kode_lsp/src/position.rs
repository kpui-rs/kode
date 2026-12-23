// @author kongweiguang
#![deny(unsafe_code)]

//! Lossless conversion between UTF-8 byte columns and LSP encoded columns.

use serde_json::Value;

use crate::error::LspError;

/// Position encoding supported by the LSP 3.17 protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PositionEncodingKind {
    /// Count UTF-8 code units, equal to UTF-8 bytes.
    Utf8,
    /// Count UTF-16 code units, including two units for supplementary scalars.
    Utf16,
    /// Count Unicode scalar values as UTF-32 code units.
    Utf32,
}

impl PositionEncodingKind {
    /// Returns the wire name used by LSP capabilities.
    #[must_use]
    pub const fn as_lsp_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf16 => "utf-16",
            Self::Utf32 => "utf-32",
        }
    }

    /// Negotiates the server's selected encoding, defaulting to UTF-16 when omitted.
    pub fn from_server_capabilities(capabilities: &Value) -> Result<Self, LspError> {
        let capabilities = capabilities
            .as_object()
            .ok_or_else(|| LspError::Protocol("server capabilities must be an object".into()))?;
        match capabilities.get("positionEncoding") {
            None => Ok(Self::Utf16),
            Some(Value::String(encoding)) if encoding == "utf-8" => Ok(Self::Utf8),
            Some(Value::String(encoding)) if encoding == "utf-16" => Ok(Self::Utf16),
            Some(Value::String(encoding)) if encoding == "utf-32" => Ok(Self::Utf32),
            Some(Value::String(encoding)) => {
                Err(LspError::UnsupportedPositionEncoding(encoding.clone()))
            }
            Some(_) => Err(LspError::Protocol(
                "positionEncoding must be a string".into(),
            )),
        }
    }
}

/// Position conversion failure with explicit boundary and scalar diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PositionError {
    /// The zero-based line does not exist in the source.
    LineOutOfBounds {
        /// Requested line number.
        line: usize,
    },
    /// The requested column is beyond the line's encoded length.
    ColumnOutOfBounds {
        /// Requested zero-based column.
        column: usize,
        /// Maximum complete column on the line.
        maximum: usize,
    },
    /// The requested offset falls inside one Unicode scalar value.
    MidScalar {
        /// Requested encoded-unit column.
        column: usize,
    },
    /// An input UTF-16 line contains an unpaired surrogate before the requested column.
    UnpairedSurrogate {
        /// UTF-16 code-unit index of the unmatched surrogate.
        unit_index: usize,
    },
}

/// Codec bound to the server's negotiated position encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionCodec {
    encoding: PositionEncodingKind,
}

impl PositionCodec {
    /// Creates a codec after explicit server negotiation or UTF-16 defaulting.
    #[must_use]
    pub const fn new(encoding: PositionEncodingKind) -> Self {
        Self { encoding }
    }

    /// Returns the negotiated encoding for diagnostics and cache keys.
    #[must_use]
    pub const fn encoding(self) -> PositionEncodingKind {
        self.encoding
    }

    /// Negotiates from the server capabilities object.
    pub fn negotiate(server_capabilities: &Value) -> Result<Self, LspError> {
        PositionEncodingKind::from_server_capabilities(server_capabilities).map(Self::new)
    }

    /// Converts a UTF-8 byte column into a complete encoded scalar boundary.
    pub fn to_encoded_column(
        self,
        text: &str,
        line: usize,
        utf8_column: usize,
    ) -> Result<usize, PositionError> {
        let source_line = source_line(text, line)?;
        if utf8_column > source_line.len() {
            return Err(PositionError::ColumnOutOfBounds {
                column: utf8_column,
                maximum: source_line.len(),
            });
        }
        if !source_line.is_char_boundary(utf8_column) {
            return Err(PositionError::MidScalar {
                column: utf8_column,
            });
        }
        Ok(source_line[..utf8_column]
            .chars()
            .map(|scalar| encoded_width(self.encoding, scalar))
            .sum())
    }

    /// Converts an encoded LSP column into a UTF-8 byte boundary without loss.
    pub fn to_utf8_column(
        self,
        text: &str,
        line: usize,
        encoded_column: usize,
    ) -> Result<usize, PositionError> {
        let source_line = source_line(text, line)?;
        let mut encoded = 0_usize;
        let mut utf8 = 0_usize;
        for scalar in source_line.chars() {
            if encoded == encoded_column {
                return Ok(utf8);
            }
            let width = encoded_width(self.encoding, scalar);
            let next = encoded.saturating_add(width);
            if encoded_column < next {
                return Err(PositionError::MidScalar {
                    column: encoded_column,
                });
            }
            encoded = next;
            utf8 += scalar.len_utf8();
        }
        if encoded_column == encoded {
            Ok(utf8)
        } else {
            Err(PositionError::ColumnOutOfBounds {
                column: encoded_column,
                maximum: encoded,
            })
        }
    }

    /// Validates UTF-16 code units and resolves a UTF-16 column to a UTF-8 byte offset.
    pub fn utf16_units_to_utf8_column(
        units: &[u16],
        encoded_column: usize,
    ) -> Result<usize, PositionError> {
        let mut validated_units = 0_usize;
        for decoded in char::decode_utf16(units.iter().copied()) {
            let scalar = decoded.map_err(|_| PositionError::UnpairedSurrogate {
                unit_index: validated_units,
            })?;
            validated_units += scalar.len_utf16();
        }
        let mut encoded = 0_usize;
        let mut utf8 = 0_usize;
        for decoded in char::decode_utf16(units.iter().copied()) {
            if encoded == encoded_column {
                return Ok(utf8);
            }
            let scalar = decoded.map_err(|_| PositionError::UnpairedSurrogate {
                unit_index: encoded,
            })?;
            let width = scalar.len_utf16();
            if encoded_column < encoded.saturating_add(width) {
                return Err(PositionError::MidScalar {
                    column: encoded_column,
                });
            }
            encoded += width;
            utf8 += scalar.len_utf8();
        }
        if encoded_column == encoded {
            Ok(utf8)
        } else {
            Err(PositionError::ColumnOutOfBounds {
                column: encoded_column,
                maximum: encoded,
            })
        }
    }
}

/// Returns one source line without its LF or CRLF terminator.
fn source_line(text: &str, line: usize) -> Result<&str, PositionError> {
    let value = text
        .split('\n')
        .nth(line)
        .ok_or(PositionError::LineOutOfBounds { line })?;
    Ok(value.strip_suffix('\r').unwrap_or(value))
}

/// Returns the number of units used by one scalar in the selected encoding.
fn encoded_width(encoding: PositionEncodingKind, scalar: char) -> usize {
    match encoding {
        PositionEncodingKind::Utf8 => scalar.len_utf8(),
        PositionEncodingKind::Utf16 => scalar.len_utf16(),
        PositionEncodingKind::Utf32 => 1,
    }
}
