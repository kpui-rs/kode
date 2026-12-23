// @author kongweiguang
#![deny(unsafe_code)]

//! Boundary conversion between LSP encoded positions and UTF-8 source coordinates.

use crate::error::LspError;
use crate::position::{PositionCodec, PositionEncodingKind};
use crate::protocol::{LspPosition, LspRange};

use super::types::{TextEdit, Utf8Position, Utf8Range, position_after};

/// Converts one server range into ordered UTF-8 byte columns.
pub(crate) fn decode_range(
    value: &serde_json::Value,
    text: &str,
    codec: PositionCodec,
) -> Result<Utf8Range, LspError> {
    let range = LspRange::from_value(value)?;
    let start = codec.to_utf8_column(
        text,
        usize::try_from(range.start.line).map_err(|_| {
            LspError::Protocol("range start line exceeds this host's address space".into())
        })?,
        usize::try_from(range.start.character).map_err(|_| {
            LspError::Protocol("range start column exceeds this host's address space".into())
        })?,
    )?;
    let end = codec.to_utf8_column(
        text,
        usize::try_from(range.end.line).map_err(|_| {
            LspError::Protocol("range end line exceeds this host's address space".into())
        })?,
        usize::try_from(range.end.character).map_err(|_| {
            LspError::Protocol("range end column exceeds this host's address space".into())
        })?,
    )?;
    let start_line = usize::try_from(range.start.line)
        .map_err(|_| LspError::Protocol("range start line exceeds host range".into()))?;
    let end_line = usize::try_from(range.end.line)
        .map_err(|_| LspError::Protocol("range end line exceeds host range".into()))?;
    Utf8Range::new(
        Utf8Position::new(start_line, start),
        Utf8Position::new(end_line, end),
    )
}

/// Converts one UTF-8 source position to a negotiated wire position.
pub(crate) fn encode_position(
    position: &Utf8Position,
    text: &str,
    codec: PositionCodec,
) -> Result<LspPosition, LspError> {
    let column = codec.to_encoded_column(text, position.line(), position.character())?;
    Ok(LspPosition {
        line: u64::try_from(position.line())
            .map_err(|_| LspError::Protocol("line index exceeds LSP integer range".into()))?,
        character: u64::try_from(column)
            .map_err(|_| LspError::Protocol("column exceeds LSP integer range".into()))?,
    })
}

/// Converts one UTF-8 range to negotiated LSP positions.
pub(crate) fn encode_range(
    range: &Utf8Range,
    text: &str,
    codec: PositionCodec,
) -> Result<LspRange, LspError> {
    if position_after(range.start(), range.end()) {
        return Err(LspError::Protocol(
            "UTF-8 range start follows its end".into(),
        ));
    }
    Ok(LspRange {
        start: encode_position(range.start(), text, codec)?,
        end: encode_position(range.end(), text, codec)?,
    })
}

/// Resolves a UTF-8 line and byte column into an absolute source byte offset.
pub(crate) fn position_to_offset(text: &str, position: &Utf8Position) -> Result<usize, LspError> {
    let mut line_start = 0_usize;
    for line in 0..position.line() {
        let remaining = text.get(line_start..).ok_or(LspError::Position(
            crate::PositionError::LineOutOfBounds { line },
        ))?;
        let newline = remaining.find('\n').ok_or_else(|| {
            LspError::Position(crate::PositionError::LineOutOfBounds {
                line: position.line(),
            })
        })?;
        line_start = line_start
            .checked_add(newline + 1)
            .ok_or_else(|| LspError::Protocol("source offset overflow".into()))?;
    }
    let remaining = text.get(line_start..).ok_or_else(|| {
        LspError::Position(crate::PositionError::LineOutOfBounds {
            line: position.line(),
        })
    })?;
    let line_end = remaining.find('\n').unwrap_or(remaining.len());
    let line_text = remaining[..line_end]
        .strip_suffix('\r')
        .map_or(&remaining[..line_end], |value| value);
    if position.character() > line_text.len() {
        return Err(LspError::Position(
            crate::PositionError::ColumnOutOfBounds {
                column: position.character(),
                maximum: line_text.len(),
            },
        ));
    }
    if !line_text.is_char_boundary(position.character()) {
        return Err(LspError::Position(crate::PositionError::MidScalar {
            column: position.character(),
        }));
    }
    line_start
        .checked_add(position.character())
        .ok_or_else(|| LspError::Protocol("source offset overflow".into()))
}

/// Applies validated non-overlapping edits from end to start to preserve source offsets.
pub(crate) fn apply_text_edits(text: &str, edits: &[TextEdit]) -> Result<String, LspError> {
    let mut ranges = edits
        .iter()
        .map(|edit| {
            let start = position_to_offset(text, edit.range().start())?;
            let end = position_to_offset(text, edit.range().end())?;
            if start > end {
                return Err(LspError::Protocol("text edit range is reversed".into()));
            }
            Ok((start, end, edit.new_text()))
        })
        .collect::<Result<Vec<_>, LspError>>()?;
    ranges.sort_by_key(|(start, end, _)| (*start, *end));
    for pair in ranges.windows(2) {
        let (previous_start, previous_end, _) = pair[0];
        let (next_start, _, _) = pair[1];
        if next_start < previous_end || (next_start == previous_start && next_start == previous_end)
        {
            return Err(LspError::OverlappingEdits("active document".into()));
        }
    }
    let mut updated = text.to_owned();
    for (start, end, replacement) in ranges.into_iter().rev() {
        updated.replace_range(start..end, replacement);
    }
    Ok(updated)
}

/// Counts the units used by a replacement range in the negotiated position encoding.
pub(crate) fn encoded_length(text: &str, encoding: PositionEncodingKind) -> Result<u64, LspError> {
    let length = text.chars().try_fold(0_usize, |total, scalar| {
        let width = match encoding {
            PositionEncodingKind::Utf8 => scalar.len_utf8(),
            PositionEncodingKind::Utf16 => scalar.len_utf16(),
            PositionEncodingKind::Utf32 => 1,
        };
        total.checked_add(width)
    });
    length
        .and_then(|value| u64::try_from(value).ok())
        .ok_or_else(|| LspError::Protocol("encoded range length overflow".into()))
}
