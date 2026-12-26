// @author kongweiguang
#![deny(unsafe_code)]

//! Hierarchical LSP `DocumentSymbol[]` and flat `SymbolInformation[]` decoder for Outline.

use serde_json::Value;

use crate::error::LspError;

/// Maximum symbol nodes decoded per document to keep Outline emission bounded.
pub const MAX_DOCUMENT_SYMBOLS: usize = 2_048;

/// Normalized symbol node consumed directly by Outline and Quick Open `@symbol`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LspDocumentSymbol {
    /// Symbol display identifier (for example `apply_edit` or `WorkbenchState`).
    pub name: String,
    /// Concise normalized kind badge (`fn`, `struct`, `impl`, `enum`, `mod`, `const`, ...).
    pub kind: String,
    /// 1-based line where the symbol declaration begins.
    pub line: u64,
    /// 1-based column where the symbol declaration begins.
    pub col: u64,
    /// Nested child symbols (methods, fields, inner types).
    pub children: Vec<Self>,
}

/// Decodes `textDocument/documentSymbol` responses (`DocumentSymbol[]` or `SymbolInformation[]`).
pub fn decode_document_symbols(value: &Value) -> Result<Vec<LspDocumentSymbol>, LspError> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let array = value.as_array().ok_or_else(|| {
        LspError::Protocol("documentSymbol response must be an array or null".into())
    })?;
    let mut budget = MAX_DOCUMENT_SYMBOLS;
    let mut out = Vec::new();
    for raw in array {
        if budget == 0 {
            break;
        }
        if let Some(sym) = decode_one_symbol(raw, &mut budget) {
            out.push(sym);
        }
    }
    Ok(out)
}

fn decode_one_symbol(value: &Value, budget: &mut usize) -> Option<LspDocumentSymbol> {
    if *budget == 0 {
        return None;
    }
    let name = value.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let kind_num = value.get("kind").and_then(Value::as_u64).unwrap_or(0);
    let pos = value
        .get("selectionRange")
        .or_else(|| value.get("range"))
        .or_else(|| value.get("location").and_then(|l| l.get("range")))
        .and_then(|r| r.get("start"));
    let line = pos
        .and_then(|p| p.get("line"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(1);
    let col = pos
        .and_then(|p| p.get("character"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(1);
    *budget = budget.saturating_sub(1);

    let mut children = Vec::new();
    if let Some(raw_children) = value.get("children").and_then(Value::as_array) {
        for child in raw_children {
            if *budget == 0 {
                break;
            }
            if let Some(decoded) = decode_one_symbol(child, budget) {
                children.push(decoded);
            }
        }
    }
    Some(LspDocumentSymbol {
        name: name.to_owned(),
        kind: symbol_kind_label(kind_num).to_owned(),
        line,
        col,
        children,
    })
}

/// Maps LSP `SymbolKind` discriminants (`1..=26`) to compact Outline badges.
#[must_use]
pub const fn symbol_kind_label(kind: u64) -> &'static str {
    match kind {
        2 => "mod",
        3 => "ns",
        5 => "class",
        6 => "method",
        7 => "prop",
        8 => "field",
        9 => "ctor",
        10 => "enum",
        11 => "interface",
        12 => "fn",
        13 => "var",
        14 => "const",
        22 => "member",
        23 => "struct",
        25 => "type",
        _ => "sym",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_nested_document_symbols_and_flat_symbol_information() {
        let nested = json!([{
            "name": "Workbench",
            "kind": 23,
            "selectionRange": { "start": { "line": 9, "character": 11 }, "end": { "line": 9, "character": 20 } },
            "children": [{
                "name": "open_file",
                "kind": 6,
                "selectionRange": { "start": { "line": 14, "character": 7 }, "end": { "line": 14, "character": 16 } }
            }]
        }]);
        let decoded = decode_document_symbols(&nested).unwrap_or_default();
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].kind, "struct");
        assert_eq!(decoded[0].line, 10);
        assert_eq!(decoded[0].children[0].kind, "method");
        assert_eq!(decoded[0].children[0].line, 15);

        let flat = json!([{
            "name": "helper",
            "kind": 12,
            "location": { "uri": "file:///a.rs", "range": { "start": { "line": 2, "character": 3 }, "end": { "line": 2, "character": 9 } } }
        }]);
        let flat_out = decode_document_symbols(&flat).unwrap_or_default();
        assert_eq!(flat_out[0].kind, "fn");
        assert_eq!(flat_out[0].line, 3);
        assert_eq!(flat_out[0].col, 4);
    }
}
