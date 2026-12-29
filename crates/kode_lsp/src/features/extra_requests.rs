// @author kongweiguang
#![deny(unsafe_code)]

//! Additional typed LSP 3.17 requests (`completionItem/resolve`, `typeDefinition`, `prepareRename`,
//! `executeCommand`, `inlayHint`, `documentSymbol`, `signatureHelp`, `workspace/symbol`).

use serde_json::{Map, Value};

use kode_core::services::CancellationToken;

use crate::document_symbols::{LspDocumentSymbol, decode_document_symbols};
use crate::error::LspError;
use crate::inlay_hints::{InlayHintItem, decode_inlay_hints};
use crate::position::PositionCodec;
use crate::workspace_sync::LspDocumentSnapshot;

use super::client::{LspFeatureClient, codec_for, document_position_object, position_params};
use super::decode::{completion_item, locations, parse_hover_content, plain_content};
use super::position::{decode_range, encode_range};
use super::request::LspFeatureRequest;
use super::types::{CompletionItem, HoverContent, LocationLink, Utf8Position, Utf8Range};

/// Decoded parameter entry inside a [`SignatureInformation`] overload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterInformation {
    /// Parameter label text (resolved from either string or `[start, end]` offsets).
    pub label: String,
    /// Optional parameter documentation block.
    pub documentation: Option<HoverContent>,
}

/// Decoded overload entry inside a [`SignatureHelpResult`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureInformation {
    /// Full callable signature label.
    pub label: String,
    /// Optional signature documentation block.
    pub documentation: Option<HoverContent>,
    /// Parameter entries belonging to this overload.
    pub parameters: Vec<ParameterInformation>,
    /// Optional per-signature active parameter override.
    pub active_parameter: Option<usize>,
}

/// Decoded `textDocument/signatureHelp` payload with full overload and parameter docs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignatureHelpResult {
    /// Formatted callable signatures returned by the language server.
    pub signatures: Vec<String>,
    /// Zero-based active signature index.
    pub active_signature: usize,
    /// Zero-based active parameter index for the selected signature.
    pub active_parameter: usize,
    /// Rich overload entries preserving signature and parameter documentation.
    pub signature_details: Vec<SignatureInformation>,
}

/// Result returned by `textDocument/prepareRename`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PrepareRenameResult {
    /// Server allows renaming the explicit range and optional initial placeholder.
    Range {
        /// Validated UTF-8 identifier range.
        range: Utf8Range,
        /// Optional placeholder string suggested by the server.
        placeholder: Option<String>,
    },
    /// Server delegated range selection to the client's default word behavior.
    DefaultBehavior,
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
    /// Resolves lazy fields (`documentation`, `detail`, `additionalTextEdits`) for one item.
    pub fn completion_item_resolve(
        &self,
        document: &LspDocumentSnapshot,
        item: &CompletionItem,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<CompletionItem>, LspError> {
        let codec = codec_for(document.stamp());
        let source = document.source();
        let params = item.raw_item().clone();
        self.start(
            "completionItem/resolve",
            document,
            params,
            cancellation,
            move |value| completion_item(value, &source, codec),
        )
    }

    /// Requests `textDocument/typeDefinition` using negotiated position and location decoding.
    pub fn type_definition(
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
            "textDocument/typeDefinition",
            document,
            params,
            cancellation,
            move |value| locations(value, &sources, &origin_source, codec),
        )
    }

    /// Requests `textDocument/prepareRename` before opening an interactive rename input.
    pub fn prepare_rename(
        &self,
        document: &LspDocumentSnapshot,
        position: Utf8Position,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Option<PrepareRenameResult>>, LspError> {
        let codec = codec_for(document.stamp());
        let params = position_params(document.uri(), &position, document.text(), codec)?;
        let source = document.source();
        self.start(
            "textDocument/prepareRename",
            document,
            params,
            cancellation,
            move |value| decode_prepare_rename(value, &source, codec),
        )
    }

    /// Requests `workspace/executeCommand` with the server-declared command id and arguments.
    pub fn execute_command(
        &self,
        document: &LspDocumentSnapshot,
        command: impl Into<String>,
        arguments: Vec<Value>,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Value>, LspError> {
        let mut params = Map::new();
        params.insert("command".into(), Value::String(command.into()));
        params.insert("arguments".into(), Value::Array(arguments));
        self.start(
            "workspace/executeCommand",
            document,
            Value::Object(params),
            cancellation,
            |value| Ok(value.clone()),
        )
    }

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
        let mut params = Map::new();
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

/// Decodes LSP `prepareRename` responses (`null`, `Range`, `{ range, placeholder }`, or default).
fn decode_prepare_rename(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<Option<PrepareRenameResult>, LspError> {
    if value.is_null() {
        return Ok(None);
    }
    if value.get("defaultBehavior").and_then(Value::as_bool) == Some(true) {
        return Ok(Some(PrepareRenameResult::DefaultBehavior));
    }
    if let Some(range_val) = value.get("range") {
        let range = decode_range(range_val, source, codec)?;
        let placeholder = value
            .get("placeholder")
            .and_then(Value::as_str)
            .map(str::to_owned);
        return Ok(Some(PrepareRenameResult::Range { range, placeholder }));
    }
    let range = decode_range(value, source, codec)?;
    Ok(Some(PrepareRenameResult::Range {
        range,
        placeholder: None,
    }))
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

/// Decodes LSP `SignatureHelp` responses including overload and parameter documentation.
fn decode_signature_help(value: &Value) -> Result<SignatureHelpResult, LspError> {
    if value.is_null() {
        return Ok(SignatureHelpResult::default());
    }
    let Some(obj) = value.as_object() else {
        return Err(LspError::Protocol(
            "signatureHelp response must be an object or null".into(),
        ));
    };
    let mut signatures = Vec::new();
    let mut signature_details = Vec::new();
    if let Some(items) = obj.get("signatures").and_then(Value::as_array) {
        for item in items.iter().take(8) {
            let Some(label) = item.get("label").and_then(Value::as_str) else {
                continue;
            };
            let documentation = decode_optional_doc(item.get("documentation"))?;
            let parameters = decode_parameters(label, item.get("parameters"))?;
            let active_parameter = item
                .get("activeParameter")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            signatures.push(label.to_owned());
            signature_details.push(SignatureInformation {
                label: label.to_owned(),
                documentation,
                parameters,
                active_parameter,
            });
        }
    }
    let active_signature = obj
        .get("activeSignature")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let active_parameter = obj
        .get("activeParameter")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .or_else(|| {
            signature_details
                .get(active_signature)
                .and_then(|s| s.active_parameter)
        })
        .unwrap_or(0);
    Ok(SignatureHelpResult {
        signatures,
        active_signature,
        active_parameter,
        signature_details,
    })
}

fn decode_parameters(
    sig_label: &str,
    raw: Option<&Value>,
) -> Result<Vec<ParameterInformation>, LspError> {
    let Some(array) = raw.and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(array.len());
    for entry in array {
        let label = match entry.get("label") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(pair)) if pair.len() == 2 => {
                let start = pair[0].as_u64().unwrap_or(0) as usize;
                let end = pair[1].as_u64().unwrap_or(0) as usize;
                slice_utf16_label(sig_label, start, end)
            }
            _ => continue,
        };
        let documentation = decode_optional_doc(entry.get("documentation"))?;
        out.push(ParameterInformation {
            label,
            documentation,
        });
    }
    Ok(out)
}

fn decode_optional_doc(raw: Option<&Value>) -> Result<Option<HoverContent>, LspError> {
    match raw {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(plain_content(text.clone()))),
        Some(obj @ Value::Object(_)) => parse_hover_content(obj).map(Some),
        Some(_) => Err(LspError::Protocol(
            "signature documentation must be a string or markup object".into(),
        )),
    }
}

fn slice_utf16_label(label: &str, start_u16: usize, end_u16: usize) -> String {
    let start = crate::codec::LspCodec::utf16_to_utf8(label, start_u16 as u64);
    let end = crate::codec::LspCodec::utf16_to_utf8(label, end_u16 as u64).max(start);
    label.get(start..end).unwrap_or("").to_owned()
}
