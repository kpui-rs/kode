// @author kongweiguang
#![deny(unsafe_code)]

//! LSP 3.17 `textDocument/inlayHint` decoding and non-caret-shifting visual line projection.

use serde_json::Value;

use crate::error::LspError;

/// Maximum inlay hints decoded per request to keep frame emission bounded.
pub const MAX_INLAY_HINTS: usize = 512;

/// Semantic kind of one inline ghost hint rendered without altering buffer offsets or caret math.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlayHintKind {
    /// Inferred type annotation (`: usize`).
    Type,
    /// Parameter name hint (`timeout:`).
    Parameter,
    /// Unspecified hint kind from the server.
    Other,
}

/// One decoded inline ghost hint anchored at a 1-based `(line, col)` coordinate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayHintItem {
    /// 1-based document line number.
    pub line: u64,
    /// 1-based UTF-16 column offset on `line`.
    pub col: u64,
    /// Display text rendered inline after/before the anchor token.
    pub label: String,
    /// Semantic kind styling the hint pill subtly.
    pub kind: InlayHintKind,
    /// Whether to insert leading visual gap before the label.
    pub padding_left: bool,
    /// Whether to insert trailing visual gap after the label.
    pub padding_right: bool,
}

/// Decodes an LSP `textDocument/inlayHint` response into sorted [`InlayHintItem`] entries.
pub fn decode_inlay_hints(value: &Value) -> Result<Vec<InlayHintItem>, LspError> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let array = value
        .as_array()
        .ok_or_else(|| LspError::Protocol("inlayHint response must be an array or null".into()))?;
    let mut out = Vec::with_capacity(array.len().min(MAX_INLAY_HINTS));
    for raw in array.iter().take(MAX_INLAY_HINTS) {
        let Some(pos) = raw.get("position") else {
            continue;
        };
        let Some(line0) = pos.get("line").and_then(Value::as_u64) else {
            continue;
        };
        let Some(col0) = pos.get("character").and_then(Value::as_u64) else {
            continue;
        };
        let label = decode_label(raw.get("label"));
        if label.is_empty() {
            continue;
        }
        let kind = match raw.get("kind").and_then(Value::as_u64) {
            Some(1) => InlayHintKind::Type,
            Some(2) => InlayHintKind::Parameter,
            _ => InlayHintKind::Other,
        };
        out.push(InlayHintItem {
            line: line0.saturating_add(1),
            col: col0.saturating_add(1),
            label,
            kind,
            padding_left: raw.get("paddingLeft").and_then(Value::as_bool).unwrap_or(false),
            padding_right: raw.get("paddingRight").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    out.sort_by_key(|h| (h.line, h.col));
    Ok(out)
}

/// Returns all hints anchored on 1-based `line`, ordered by column without mutating caret math.
#[must_use]
pub fn hints_for_line(hints: &[InlayHintItem], line_1based: u64) -> Vec<&InlayHintItem> {
    hints.iter().filter(|h| h.line == line_1based).collect()
}

fn decode_label(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => {
            let mut joined = String::new();
            for part in parts {
                if let Some(piece) = part.get("value").and_then(Value::as_str) {
                    joined.push_str(piece);
                }
            }
            joined
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_string_and_multipart_inlay_hints_sorted_by_line_and_col() {
        let payload = json!([
            { "position": { "line": 4, "character": 12 }, "label": [{ "value": "timeout" }, { "value": ": " }], "kind": 2, "paddingRight": true },
            { "position": { "line": 1, "character": 8 }, "label": ": usize", "kind": 1, "paddingLeft": true }
        ]);
        let hints = decode_inlay_hints(&payload).unwrap_or_default();
        assert_eq!(hints.len(), 2);
        assert_eq!(hints[0].line, 2);
        assert_eq!(hints[0].kind, InlayHintKind::Type);
        assert_eq!(hints[0].label, ": usize");
        assert!(hints[0].padding_left);
        assert_eq!(hints_for_line(&hints, 5)[0].label, "timeout: ");
        assert_eq!(hints_for_line(&hints, 5)[0].kind, InlayHintKind::Parameter);
    }
}
