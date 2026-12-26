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
use super::position::encode_range;
use super::request::LspFeatureRequest;
use super::types::{Utf8Position, Utf8Range};

/// Decoded `textDocument/signatureHelp` payload free of `serde_json` types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignatureHelpResult {
    /// Formatted callable signatures returned by the language server.
    pub signatures: Vec<String>,
    /// Zero-based active parameter index for the selected signature.
    pub active_parameter: usize,
}

impl LspFeatureClient {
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
