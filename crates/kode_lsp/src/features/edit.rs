// @author kongweiguang
#![deny(unsafe_code)]

//! Typed workspace edit decoding with source-aware UTF-8 validation and disk fallbacks.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use crate::error::LspError;
use crate::position::PositionCodec;

use super::position::{apply_text_edits, decode_range, position_to_offset};
use super::target_source::load_workspace_target_source;
use super::types::{TextEdit, Utf8Range};

/// Non-text file system resource operation carried in LSP `documentChanges`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResourceOperation {
    /// Creates a new file at `uri`.
    Create {
        /// Target file URI.
        uri: String,
        /// Overwrite existing file if present.
        overwrite: bool,
        /// Do nothing if the file already exists.
        ignore_if_exists: bool,
    },
    /// Renames or moves a file from `old_uri` to `new_uri`.
    Rename {
        /// Existing file URI.
        old_uri: String,
        /// Destination file URI.
        new_uri: String,
        /// Overwrite destination if present.
        overwrite: bool,
        /// Do nothing if destination exists.
        ignore_if_exists: bool,
    },
    /// Deletes a file or directory at `uri`.
    Delete {
        /// Target file URI.
        uri: String,
        /// Delete directory contents recursively.
        recursive: bool,
        /// Ignore missing targets.
        ignore_if_not_exists: bool,
    },
}

/// Text edits associated with one document URI, optional version, and disk fingerprint.
pub struct DocumentEdits {
    uri: String,
    version: Option<i64>,
    edits: Vec<TextEdit>,
    from_disk: bool,
    disk_fingerprint: Option<(u64, usize)>,
}

/// A validated set of non-overlapping UTF-8 edits and optional resource operations.
pub struct WorkspaceEdit {
    documents: Vec<DocumentEdits>,
    resource_operations: Vec<ResourceOperation>,
}

impl fmt::Debug for DocumentEdits {
    /// Formats URI, version, disk origin, and edit count while omitting edit contents.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DocumentEdits")
            .field("uri", &self.uri)
            .field("version", &self.version)
            .field("edit_count", &self.edits.len())
            .field("from_disk", &self.from_disk)
            .field("disk_fingerprint", &self.disk_fingerprint)
            .finish()
    }
}

impl fmt::Debug for WorkspaceEdit {
    /// Formats document and resource-operation counts without exposing replacements.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkspaceEdit")
            .field("documents", &self.documents)
            .field("resource_operations", &self.resource_operations)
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

    /// Returns whether range validation read this closed file from disk.
    #[must_use]
    pub const fn from_disk(&self) -> bool {
        self.from_disk
    }

    /// Returns `(fnv1a_64, byte_len)` captured when a closed file was read from disk.
    #[must_use]
    pub const fn disk_fingerprint(&self) -> Option<(u64, usize)> {
        self.disk_fingerprint
    }
}

struct GroupedDoc {
    uri: String,
    version: Option<i64>,
    source: String,
    edits: Vec<TextEdit>,
    from_disk: bool,
    disk_fingerprint: Option<(u64, usize)>,
}

impl WorkspaceEdit {
    /// Decodes `changes` and/or `documentChanges` using open sources and local disk fallback.
    pub fn from_value(
        value: &Value,
        sources: &HashMap<String, Arc<str>>,
        codec: PositionCodec,
    ) -> Result<Self, LspError> {
        Self::from_value_with_roots(value, sources, &[], codec)
    }

    /// Decodes a workspace edit while restricting closed-file disk reads to `workspace_roots`.
    ///
    /// When both `documentChanges` and `changes` appear, `documentChanges` takes precedence for
    /// any canonical URI present in both collections, and non-overlapping URIs are merged cleanly.
    pub fn from_value_with_roots(
        value: &Value,
        sources: &HashMap<String, Arc<str>>,
        workspace_roots: &[PathBuf],
        codec: PositionCodec,
    ) -> Result<Self, LspError> {
        let object = value
            .as_object()
            .ok_or_else(|| LspError::Protocol("workspace edit must be an object".into()))?;
        let mut grouped = HashMap::<String, GroupedDoc>::new();
        let mut resource_operations = Vec::new();
        let mut doc_changes_uris = std::collections::HashSet::<String>::new();

        if let Some(document_changes) = object.get("documentChanges") {
            let entries = document_changes
                .as_array()
                .ok_or_else(|| LspError::Protocol("documentChanges must be an array".into()))?;
            for change in entries {
                if let Some(kind) = change.get("kind").and_then(Value::as_str) {
                    resource_operations.push(parse_resource_operation(kind, change)?);
                    continue;
                }
                let document = change.get("textDocument").ok_or_else(|| {
                    LspError::Protocol("documentChanges entry must have textDocument or kind".into())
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
                let canonical = crate::codec::canonicalize_file_uri(uri);
                doc_changes_uris.insert(canonical.clone());
                let resolved = resolve_source(uri, &canonical, sources, workspace_roots)?;
                let parsed = parse_edit_array(edits, &resolved.text, codec)?;
                merge_grouped(&mut grouped, canonical, uri, version, resolved, parsed);
            }
        }

        if let Some(changes) = object.get("changes") {
            let changes = changes
                .as_object()
                .ok_or_else(|| LspError::Protocol("workspace changes must be an object".into()))?;
            for (uri, edits) in changes {
                let canonical = crate::codec::canonicalize_file_uri(uri);
                if doc_changes_uris.contains(&canonical) {
                    continue;
                }
                let resolved = resolve_source(uri, &canonical, sources, workspace_roots)?;
                let parsed = parse_edit_array(edits, &resolved.text, codec)?;
                merge_grouped(&mut grouped, canonical, uri, None, resolved, parsed);
            }
        }

        let mut documents = Vec::with_capacity(grouped.len());
        for (_, mut doc) in grouped {
            sort_and_validate_edits(&doc.source, &mut doc.edits)?;
            documents.push(DocumentEdits {
                uri: doc.uri,
                version: doc.version,
                edits: doc.edits,
                from_disk: doc.from_disk,
                disk_fingerprint: doc.disk_fingerprint,
            });
        }
        documents.sort_by(|left, right| left.uri.cmp(&right.uri));
        Ok(Self {
            documents,
            resource_operations,
        })
    }

    /// Returns all per-document edits in stable URI order.
    #[must_use]
    pub fn documents(&self) -> &[DocumentEdits] {
        &self.documents
    }

    /// Returns any file creation, rename, or deletion operations in server order.
    #[must_use]
    pub fn resource_operations(&self) -> &[ResourceOperation] {
        &self.resource_operations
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

struct ResolvedSource<'a> {
    text: Cow<'a, str>,
    from_disk: bool,
    disk_fingerprint: Option<(u64, usize)>,
}

/// Resolves an edit target from open `sources`, falling back to validated disk UTF-8 reads.
fn resolve_source<'a>(
    uri: &str,
    canonical: &str,
    sources: &'a HashMap<String, Arc<str>>,
    workspace_roots: &[PathBuf],
) -> Result<ResolvedSource<'a>, LspError> {
    if let Some(found) = sources
        .get(uri)
        .or_else(|| sources.get(canonical))
        .or_else(|| {
            sources
                .iter()
                .find(|(k, _)| crate::codec::canonicalize_file_uri(k) == canonical)
                .map(|(_, v)| v)
        })
    {
        return Ok(ResolvedSource {
            text: Cow::Borrowed(found.as_ref()),
            from_disk: false,
            disk_fingerprint: None,
        });
    }
    let loaded = load_workspace_target_source(uri, workspace_roots)?;
    Ok(ResolvedSource {
        text: Cow::Owned(loaded.text),
        from_disk: true,
        disk_fingerprint: Some((loaded.fingerprint, loaded.byte_len)),
    })
}

fn merge_grouped(
    grouped: &mut HashMap<String, GroupedDoc>,
    canonical: String,
    uri: &str,
    version: Option<i64>,
    resolved: ResolvedSource<'_>,
    parsed: Vec<TextEdit>,
) {
    if let Some(existing) = grouped.get_mut(&canonical) {
        existing.edits.extend(parsed);
        if existing.version.is_none() {
            existing.version = version;
        }
    } else {
        grouped.insert(
            canonical,
            GroupedDoc {
                uri: uri.to_owned(),
                version,
                source: resolved.text.into_owned(),
                edits: parsed,
                from_disk: resolved.from_disk,
                disk_fingerprint: resolved.disk_fingerprint,
            },
        );
    }
}

fn parse_edit_array(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<Vec<TextEdit>, LspError> {
    let values = value
        .as_array()
        .ok_or_else(|| LspError::Protocol("text edits must be an array".into()))?;
    values
        .iter()
        .map(|item| parse_text_edit(item, source, codec))
        .collect()
}

fn sort_and_validate_edits(source: &str, edits: &mut [TextEdit]) -> Result<(), LspError> {
    let mut offsets = edits
        .iter()
        .enumerate()
        .map(|(idx, edit)| {
            let start = position_to_offset(source, edit.range().start())?;
            let end = position_to_offset(source, edit.range().end())?;
            Ok((start, end, idx))
        })
        .collect::<Result<Vec<_>, LspError>>()?;
    offsets.sort_by_key(|(start, end, _)| (*start, *end));
    let sorted: Vec<TextEdit> = offsets.iter().map(|(_, _, idx)| edits[*idx].clone()).collect();
    let _ = apply_text_edits(source, &sorted)?;
    edits.clone_from_slice(&sorted);
    Ok(())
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

fn parse_resource_operation(kind: &str, value: &Value) -> Result<ResourceOperation, LspError> {
    let options = value.get("options");
    let flag = |name: &str| {
        options
            .and_then(|o| o.get(name))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let req_str = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| LspError::Protocol(format!("resource operation missing {key}")))
    };
    match kind {
        "create" => Ok(ResourceOperation::Create {
            uri: req_str("uri")?,
            overwrite: flag("overwrite"),
            ignore_if_exists: flag("ignoreIfExists"),
        }),
        "rename" => Ok(ResourceOperation::Rename {
            old_uri: req_str("oldUri")?,
            new_uri: req_str("newUri")?,
            overwrite: flag("overwrite"),
            ignore_if_exists: flag("ignoreIfExists"),
        }),
        "delete" => Ok(ResourceOperation::Delete {
            uri: req_str("uri")?,
            recursive: flag("recursive"),
            ignore_if_not_exists: flag("ignoreIfNotExists"),
        }),
        other => Err(LspError::Protocol(format!(
            "unsupported workspace resource operation kind: {other}"
        ))),
    }
}

/// Parses a range used by a code-action or formatting context.
pub(crate) fn parse_context_range(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<Utf8Range, LspError> {
    decode_range(value, source, codec)
}
