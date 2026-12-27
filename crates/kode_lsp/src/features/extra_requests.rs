// @author kongweiguang
#![deny(unsafe_code)]

//! Additional typed LSP 3.17 requests (`inlayHint`, `documentSymbol`, `signatureHelp`).

use serde_json::Value;

use kode_core::services::CancellationToken;

use crate::document_symbols::{LspDocumentSymbol, decode_document_symbols};
use crate::error::LspError;
use crate::inlay_hints::{InlayHintItem, decode_inlay_hints};
use crate::workspace_sync::LspDocumentSnapshot;

use super::client::{LspFeatureClient, codec_for, document_position_object, position_params};
use super::decode::locations;
use super::position::encode_range;
use super::request::LspFeatureRequest;
use super::types::{LocationLink, Utf8Position, Utf8Range};

/// Decoded `textDocument/signatureHelp` payload free of `serde_json` types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignatureHelpResult {
    /// Formatted callable signatures returned by the language server.
    pub signatures: Vec<String>,
    /// Zero-based active parameter index for the selected signature.
    pub active_parameter: usize,
}

/// Decoded `workspace/symbol` entry free of `serde_json` types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSymbolItem {
    /// Symbol name returned by the language server.
    pub name: String,
    /// LSP `SymbolKind` integer discriminant.
    pub kind: u32,
    /// Target document URI (`file:///...`).
    pub uri: String,
    /// One-based line number (`1` when server omitted range).
    pub line: u64,
    /// One-based column number (`1` when server omitted range).
    pub col: u64,
}

impl LspFeatureClient {
    /// Requests implementations using the same negotiated position and location decoding as definitions.
    pub fn implementation(
        &self,
        document: &LspDocumentSnapshot,
        position: Utf8Position,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<LocationLink>>, LspError> {
        let codec = codec_for(document.stamp());
        let params = position_params(document.uri(), &position, document.text(), codec)?;
        let sources = document.workspace_texts();
        let origin_source = document.source();
        self.start(
            "textDocument/implementation",
            document,
            params,
            cancellation,
            move |value| locations(value, &sources, &origin_source, codec),
        )
    }

    /// Requests `textDocument/inlayHint` for one UTF-8 source range.
    pub fn inlay_hints(
        &self,
        document: &LspDocumentSnapshot,
        range: Utf8Range,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<InlayHintItem>>, LspError> {
        let codec = codec_for(document.stamp());
        let mut params = document_position_object(document.uri());
        params.insert(
            "range".into(),
            encode_range(&range, document.text(), codec)?.to_value(),
        );
        self.start(
            "textDocument/inlayHint",
            document,
            Value::Object(params),
            cancellation,
            decode_inlay_hints,
        )
    }

    /// Requests hierarchical `textDocument/documentSymbol` nodes for Outline projection.
    pub fn document_symbols(
        &self,
        document: &LspDocumentSnapshot,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<LspDocumentSymbol>>, LspError> {
        let params = Value::Object(document_position_object(document.uri()));
        self.start(
            "textDocument/documentSymbol",
            document,
            params,
            cancellation,
            decode_document_symbols,
        )
    }

    /// Requests `textDocument/signatureHelp` at one UTF-8 source position.
    pub fn signature_help(
        &self,
        document: &LspDocumentSnapshot,
        position: Utf8Position,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<SignatureHelpResult>, LspError> {
        let codec = codec_for(document.stamp());
        let params = position_params(document.uri(), &position, document.text(), codec)?;
        self.start(
            "textDocument/signatureHelp",
            document,
            params,
            cancellation,
            decode_signature_help,
        )
    }

    /// Requests `workspace/symbol` across the indexed workspace.
    pub fn workspace_symbols(
        &self,
        document: &LspDocumentSnapshot,
        query: &str,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<WorkspaceSymbolItem>>, LspError> {
        let mut params = serde_json::Map::new();
        params.insert("query".into(), Value::String(query.to_owned()));
        self.start(
            "workspace/symbol",
            document,
            Value::Object(params),
            cancellation,
            decode_workspace_symbols,
        )
    }
}

/// Decodes LSP `workspace/symbol` (`SymbolInformation[]` or `WorkspaceSymbol[]`).
fn decode_workspace_symbols(value: &Value) -> Result<Vec<WorkspaceSymbolItem>, LspError> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = value.as_array() else {
        return Err(LspError::Protocol(
            "workspace/symbol response must be an array or null".into(),
        ));
    };
    let mut out = Vec::with_capacity(items.len().min(64));
    for item in items.iter().take(64) {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(location) = item.get("location") else {
            continue;
        };
        let Some(uri) = location.get("uri").and_then(Value::as_str) else {
            continue;
        };
        let kind = item.get("kind").and_then(Value::as_u64).unwrap_or(0) as u32;
        let start = location.get("range").and_then(|r| r.get("start"));
        let line = start
            .and_then(|s| s.get("line"))
            .and_then(Value::as_u64)
            .map_or(1, |l| l.saturating_add(1));
        let col = start
            .and_then(|s| s.get("character"))
            .and_then(Value::as_u64)
            .map_or(1, |c| c.saturating_add(1));
        out.push(WorkspaceSymbolItem {
            name: name.to_owned(),
            kind,
            uri: uri.to_owned(),
            line,
            col,
        });
    }
    Ok(out)
}

/// Decodes LSP `SignatureHelp` responses into plain strings and active parameter index.
fn decode_signature_help(value: &Value) -> Result<SignatureHelpResult, LspError> {
    if value.is_null() {
        return Ok(SignatureHelpResult::default());
    }
    let Some(obj) = value.as_object() else {
        return Err(LspError::Protocol(
            "signatureHelp response must be an object or null".into(),
        ));
    };
    let signatures = obj
        .get("signatures")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .take(8)
                .filter_map(|item| item.get("label").and_then(Value::as_str).map(str::to_owned))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let active_sig = obj
        .get("activeSignature")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let active_parameter = obj
        .get("activeParameter")
        .and_then(Value::as_u64)
        .or_else(|| {
            obj.get("signatures")
                .and_then(Value::as_array)
                .and_then(|arr| arr.get(active_sig))
                .and_then(|s| s.get("activeParameter"))
                .and_then(Value::as_u64)
        })
        .unwrap_or(0) as usize;
    Ok(SignatureHelpResult {
        signatures,
        active_parameter,
    })
}
