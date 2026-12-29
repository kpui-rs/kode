// @author kongweiguang
#![deny(unsafe_code)]

//! Production request methods for the complete typed LSP feature surface.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Number, Value};

use kode_core::services::CancellationToken;

use crate::error::LspError;
use crate::position::PositionCodec;
use crate::session::LspSession;
use crate::stamp::AnalysisStamp;
use crate::workspace_sync::LspDocumentSnapshot;

use super::decode::{
    code_actions, completion_items, completion_list, hover_result, locations, semantic_tokens,
    text_edits,
};
use super::edit::WorkspaceEdit;
use super::position::{encode_position, encode_range};
use super::request::{LspFeatureRequest, ResultDecoder};
use super::types::{
    CodeAction, CompletionItem, CompletionList, HoverResult, LocationLink, SemanticTokensOverlay,
    TextEdit, Utf8Position, Utf8Range,
};

/// Typed feature client whose requests share the active session and stamp guards.
pub struct LspFeatureClient {
    session: Arc<LspSession>,
    timeout: Duration,
}

impl std::fmt::Debug for LspFeatureClient {
    /// Reports the session and request timeout without exposing transport internals.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LspFeatureClient")
            .field("session", &self.session)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl LspFeatureClient {
    /// Creates a feature facade with a finite upper wait bound for each request.
    #[must_use]
    pub fn new(session: Arc<LspSession>, timeout: Duration) -> Self {
        Self { session, timeout }
    }

    /// Starts completion at one UTF-8 source position returning items only.
    pub fn completion(
        &self,
        document: &LspDocumentSnapshot,
        position: Utf8Position,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<CompletionItem>>, LspError> {
        let codec = codec_for(document.stamp());
        let params = position_params(document.uri(), &position, document.text(), codec)?;
        let source = document.source();
        self.start(
            "textDocument/completion",
            document,
            params,
            cancellation,
            move |value| completion_items(value, &source, codec),
        )
    }

    /// Starts completion returning the full [`CompletionList`] including `isIncomplete`.
    pub fn completion_list(
        &self,
        document: &LspDocumentSnapshot,
        position: Utf8Position,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<CompletionList>, LspError> {
        let codec = codec_for(document.stamp());
        let params = position_params(document.uri(), &position, document.text(), codec)?;
        let source = document.source();
        self.start(
            "textDocument/completion",
            document,
            params,
            cancellation,
            move |value| completion_list(value, &source, codec),
        )
    }

    /// Starts hover at one UTF-8 source position.
    pub fn hover(
        &self,
        document: &LspDocumentSnapshot,
        position: Utf8Position,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<HoverResult>, LspError> {
        let codec = codec_for(document.stamp());
        let params = position_params(document.uri(), &position, document.text(), codec)?;
        let source = document.source();
        self.start(
            "textDocument/hover",
            document,
            params,
            cancellation,
            move |value| hover_result(value, &source, codec),
        )
    }

    /// Starts definition lookup and converts every target and origin range to UTF-8.
    pub fn definition(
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
            "textDocument/definition",
            document,
            params,
            cancellation,
            move |value| locations(value, &sources, &origin_source, codec),
        )
    }

    /// Starts reference lookup with the caller-selected declaration inclusion policy.
    pub fn references(
        &self,
        document: &LspDocumentSnapshot,
        position: Utf8Position,
        include_declaration: bool,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<LocationLink>>, LspError> {
        let codec = codec_for(document.stamp());
        let mut params = position_params(document.uri(), &position, document.text(), codec)?;
        let mut context = Map::new();
        context.insert(
            "includeDeclaration".into(),
            Value::Bool(include_declaration),
        );
        params
            .as_object_mut()
            .ok_or_else(|| LspError::Protocol("request params must be an object".into()))?
            .insert("context".into(), Value::Object(context));
        let sources = document.workspace_texts();
        let origin_source = document.source();
        self.start(
            "textDocument/references",
            document,
            params,
            cancellation,
            move |value| locations(value, &sources, &origin_source, codec),
        )
    }

    /// Starts rename and validates all returned workspace edits as non-overlapping UTF-8 edits.
    pub fn rename(
        &self,
        document: &LspDocumentSnapshot,
        position: Utf8Position,
        new_name: impl Into<String>,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<WorkspaceEdit>, LspError> {
        let codec = codec_for(document.stamp());
        let mut params = position_params(document.uri(), &position, document.text(), codec)?;
        params
            .as_object_mut()
            .ok_or_else(|| LspError::Protocol("request params must be an object".into()))?
            .insert("newName".into(), Value::String(new_name.into()));
        let sources = document.workspace_texts();
        let roots = document.workspace_roots().to_vec();
        self.start(
            "textDocument/rename",
            document,
            params,
            cancellation,
            move |value| WorkspaceEdit::from_value_with_roots(value, &sources, &roots, codec),
        )
    }

    /// Starts code-action lookup for one UTF-8 source range.
    pub fn code_actions(
        &self,
        document: &LspDocumentSnapshot,
        range: Utf8Range,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<CodeAction>>, LspError> {
        self.code_actions_with_diagnostics(document, range, Vec::new(), cancellation)
    }

    /// Starts code-action lookup attaching overlapping diagnostic JSON objects for quick fixes.
    pub fn code_actions_with_diagnostics(
        &self,
        document: &LspDocumentSnapshot,
        range: Utf8Range,
        diagnostics: Vec<Value>,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<CodeAction>>, LspError> {
        let codec = codec_for(document.stamp());
        let encoded = encode_range(&range, document.text(), codec)?;
        let mut params = document_position_object(document.uri());
        params.insert("range".into(), encoded.to_value());
        let mut context = Map::new();
        context.insert("diagnostics".into(), Value::Array(diagnostics));
        context.insert("triggerKind".into(), Value::Number(Number::from(1_u64)));
        params.insert("context".into(), Value::Object(context));
        let sources = document.workspace_texts();
        self.start(
            "textDocument/codeAction",
            document,
            Value::Object(params),
            cancellation,
            move |value| code_actions(value, &sources, codec),
        )
    }

    /// Starts code-action lookup encoding typed [`crate::diagnostics::Diagnostic`] values directly
    /// so callers without a direct `serde_json` dependency can supply overlapping diagnostics.
    pub fn code_actions_for_diagnostics(
        &self,
        document: &LspDocumentSnapshot,
        range: Utf8Range,
        diagnostics: &[&crate::diagnostics::Diagnostic],
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<CodeAction>>, LspError> {
        let codec = codec_for(document.stamp());
        let mut encoded_diags = Vec::with_capacity(diagnostics.len());
        for diag in diagnostics {
            let Ok(encoded_range) = encode_range(diag.range(), document.text(), codec) else {
                continue;
            };
            let mut obj = Map::new();
            obj.insert("range".into(), encoded_range.to_value());
            obj.insert("message".into(), Value::String(diag.message().to_owned()));
            if let Some(sev) = diag.severity() {
                obj.insert("severity".into(), Value::Number(Number::from(u64::from(sev))));
            }
            if let Some(code) = diag.code() {
                obj.insert("code".into(), Value::String(code.to_owned()));
            }
            if let Some(source) = diag.source() {
                obj.insert("source".into(), Value::String(source.to_owned()));
            }
            if let Some(data) = diag.data() {
                obj.insert("data".into(), data.clone());
            }
            encoded_diags.push(Value::Object(obj));
        }
        self.code_actions_with_diagnostics(document, range, encoded_diags, cancellation)
    }

    /// Starts full semantic-token retrieval and decodes delta positions into UTF-8 spans.
    pub fn semantic_tokens(
        &self,
        document: &LspDocumentSnapshot,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<SemanticTokensOverlay>, LspError> {
        let params = Value::Object(document_position_object(document.uri()));
        let source = document.source();
        let codec = codec_for(document.stamp());
        self.start(
            "textDocument/semanticTokens/full",
            document,
            params,
            cancellation,
            move |value| semantic_tokens(value, &source, codec),
        )
    }

    /// Starts whole-document formatting with negotiated UTF-8 source coordinates.
    pub fn formatting(
        &self,
        document: &LspDocumentSnapshot,
        tab_size: u32,
        insert_spaces: bool,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<TextEdit>>, LspError> {
        let params = formatting_params(document.uri(), tab_size, insert_spaces);
        let source = document.source();
        let codec = codec_for(document.stamp());
        self.start(
            "textDocument/formatting",
            document,
            params,
            cancellation,
            move |value| text_edits(value, &source, codec),
        )
    }

    /// Starts range formatting after converting the UTF-8 selection to negotiated LSP units.
    pub fn range_formatting(
        &self,
        document: &LspDocumentSnapshot,
        range: Utf8Range,
        tab_size: u32,
        insert_spaces: bool,
        cancellation: CancellationToken,
    ) -> Result<LspFeatureRequest<Vec<TextEdit>>, LspError> {
        let codec = codec_for(document.stamp());
        let mut params = formatting_params(document.uri(), tab_size, insert_spaces)
            .as_object()
            .cloned()
            .ok_or_else(|| LspError::Protocol("formatting params must be an object".into()))?;
        params.insert(
            "range".into(),
            encode_range(&range, document.text(), codec)?.to_value(),
        );
        let source = document.source();
        self.start(
            "textDocument/rangeFormatting",
            document,
            Value::Object(params),
            cancellation,
            move |value| text_edits(value, &source, codec),
        )
    }

    /// Confirms a response stamp remains active before a host applies its value.
    pub(crate) fn validate_active_stamp(&self, stamp: AnalysisStamp) -> Result<(), LspError> {
        self.session.validate_active_stamp(stamp)
    }

    /// Validates cancellation and stamp before enqueuing one typed session request.
    pub(super) fn start<T, F>(
        &self,
        method: &str,
        document: &LspDocumentSnapshot,
        params: Value,
        cancellation: CancellationToken,
        decode: F,
    ) -> Result<LspFeatureRequest<T>, LspError>
    where
        F: Fn(&Value) -> Result<T, LspError> + Send + Sync + 'static,
    {
        if cancellation.is_cancelled() {
            return Err(LspError::Cancelled);
        }
        let stamp = document.stamp();
        self.session.validate_active_stamp(stamp)?;
        let request = self.session.request_with_cancellation(
            method,
            Some(params),
            Some(stamp),
            self.timeout,
            cancellation,
        )?;
        let decoder: Box<ResultDecoder<T>> = Box::new(decode);
        Ok(LspFeatureRequest::new(
            request,
            Arc::clone(&self.session),
            stamp,
            decoder,
        ))
    }
}

/// Builds document and encoded-position fields for LSP position requests.
pub(super) fn position_params(
    uri: &str,
    position: &Utf8Position,
    text: &str,
    codec: PositionCodec,
) -> Result<Value, LspError> {
    let mut object = document_position_object(uri);
    object.insert(
        "position".into(),
        encode_position(position, text, codec)?.to_value(),
    );
    Ok(Value::Object(object))
}

/// Creates the shared `textDocument` and URI parameter object.
pub(super) fn document_position_object(uri: &str) -> Map<String, Value> {
    let mut document = Map::new();
    document.insert("uri".into(), Value::String(uri.to_owned()));
    let mut params = Map::new();
    params.insert("textDocument".into(), Value::Object(document));
    params
}

/// Builds formatting options with the requested indentation policy.
fn formatting_params(uri: &str, tab_size: u32, insert_spaces: bool) -> Value {
    let mut params = document_position_object(uri);
    let mut options = Map::new();
    options.insert("tabSize".into(), Value::Number(Number::from(tab_size)));
    options.insert("insertSpaces".into(), Value::Bool(insert_spaces));
    params.insert("options".into(), Value::Object(options));
    Value::Object(params)
}

/// Binds a codec to the position encoding captured by the request stamp.
pub(super) fn codec_for(stamp: AnalysisStamp) -> PositionCodec {
    PositionCodec::new(stamp.position_encoding)
}
