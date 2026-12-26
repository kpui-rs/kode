// @author kongweiguang
#![deny(unsafe_code)]

//! Typed workspace edit decoding with source-aware UTF-8 range validation.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use crate::error::LspError;
use crate::position::PositionCodec;

use super::position::{apply_text_edits, decode_range};
use super::types::{TextEdit, Utf8Range};

/// Text edits associated with one document URI and optional server version.
pub struct DocumentEdits {
    uri: String,
    version: Option<i64>,
    edits: Vec<TextEdit>,
}

/// A validated set of non-overlapping UTF-8 edits grouped by document URI.
pub struct WorkspaceEdit {
    documents: Vec<DocumentEdits>,
}

impl fmt::Debug for DocumentEdits {
    /// Formats URI, version, and edit count while omitting edit contents.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DocumentEdits")
            .field("uri", &self.uri)
            .field("version", &self.version)
            .field("edit_count", &self.edits.len())
            .finish()
    }
}

impl fmt::Debug for WorkspaceEdit {
    /// Formats document count without exposing source replacements.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkspaceEdit")
            .field("documents", &self.documents)
            .finish()
    }
}

impl DocumentEdits {
    /// Returns the document URI addressed by the edits.
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// Returns an optional server document version.
    #[must_use]
    pub const fn version(&self) -> Option<i64> {
        self.version
    }

    /// Returns the validated edit slice in ascending source order.
    #[must_use]
    pub fn edits(&self) -> &[TextEdit] {
        &self.edits
    }
}

impl WorkspaceEdit {
    /// Decodes either `changes` or `documentChanges` using available workspace sources.
    pub(crate) fn from_value(
        value: &Value,
        sources: &HashMap<String, Arc<str>>,
        codec: PositionCodec,
    ) -> Result<Self, LspError> {
        let object = value
            .as_object()
            .ok_or_else(|| LspError::Protocol("workspace edit must be an object".into()))?;
        if object.contains_key("changes") && object.contains_key("documentChanges") {
            return Err(LspError::Protocol(
                "workspace edit cannot contain both changes collections".into(),
            ));
        }
        let mut grouped = HashMap::<String, (Option<i64>, Vec<TextEdit>)>::new();
        if let Some(changes) = object.get("changes") {
            let changes = changes
                .as_object()
                .ok_or_else(|| LspError::Protocol("workspace changes must be an object".into()))?;
            for (uri, edits) in changes {
                let parsed = parse_edits(uri, edits, sources, codec)?;
                grouped.insert(uri.clone(), (None, parsed));
            }
        }
        if let Some(document_changes) = object.get("documentChanges") {
            let document_changes = document_changes
                .as_array()
                .ok_or_else(|| LspError::Protocol("documentChanges must be an array".into()))?;
            for change in document_changes {
                let document = change.get("textDocument").ok_or_else(|| {
                    LspError::Protocol("resource operations are unsupported".into())
                })?;
                let uri = document.get("uri").and_then(Value::as_str).ok_or_else(|| {
                    LspError::Protocol("text document URI must be a string".into())
                })?;
                let version = match document.get("version") {
                    Some(value) if value.is_null() => None,
                    Some(value) => Some(value.as_i64().ok_or_else(|| {
                        LspError::Protocol("text document version must be an integer".into())
                    })?),
                    None => None,
                };
                let edits = change
                    .get("edits")
                    .ok_or_else(|| LspError::Protocol("document edits are missing".into()))?;
                let parsed = parse_edits(uri, edits, sources, codec)?;
                grouped.insert(uri.to_owned(), (version, parsed));
            }
        }
        let mut documents = grouped
            .into_iter()
            .map(|(uri, (version, edits))| DocumentEdits {
                uri,
                version,
                edits,
            })
            .collect::<Vec<_>>();
        documents.sort_by(|left, right| left.uri.cmp(&right.uri));
        Ok(Self { documents })
    }

    /// Returns all per-document edits in stable URI order.
    #[must_use]
    pub fn documents(&self) -> &[DocumentEdits] {
        &self.documents
    }

    /// Applies one document's edits after the caller has validated the result stamp.
    pub fn apply_to_document(&self, uri: &str, text: &str) -> Result<Option<String>, LspError> {
        let canonical = crate::codec::canonicalize_file_uri(uri);
        let Some(document) = self.documents.iter().find(|document| {
            document.uri == uri || crate::codec::canonicalize_file_uri(&document.uri) == canonical
        }) else {
            return Ok(None);
        };
        apply_text_edits(text, &document.edits).map(Some)
    }
}

/// Parses and validates edits against the immutable source for one URI.
fn parse_edits(
    uri: &str,
    value: &Value,
    sources: &HashMap<String, Arc<str>>,
    codec: PositionCodec,
) -> Result<Vec<TextEdit>, LspError> {
    let canonical = crate::codec::canonicalize_file_uri(uri);
    let source = sources
        .get(uri)
        .or_else(|| sources.get(&canonical))
        .or_else(|| {
            sources
                .iter()
                .find(|(k, _)| crate::codec::canonicalize_file_uri(k) == canonical)
                .map(|(_, v)| v)
        })
        .ok_or_else(|| LspError::MissingDocumentText(uri.to_owned()))?;
    let values = value
        .as_array()
        .ok_or_else(|| LspError::Protocol("text edits must be an array".into()))?;
    let edits = values
        .iter()
        .map(|value| parse_text_edit(value, source, codec))
        .collect::<Result<Vec<_>, _>>()?;
    let _ = apply_text_edits(source, &edits)?;
    Ok(edits)
}

/// Parses one LSP text edit and converts its range into UTF-8 byte columns.
fn parse_text_edit(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<TextEdit, LspError> {
    let range = value
        .get("range")
        .ok_or_else(|| LspError::Protocol("text edit range is missing".into()))?;
    let new_text = value
        .get("newText")
        .and_then(Value::as_str)
        .ok_or_else(|| LspError::Protocol("text edit newText must be a string".into()))?;
    let range = decode_range(range, source, codec)?;
    Ok(TextEdit::new(range, new_text))
}

/// Parses a range used by a code-action or formatting context.
pub(crate) fn parse_context_range(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<Utf8Range, LspError> {
    decode_range(value, source, codec)
}
