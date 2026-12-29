// @author kongweiguang
#![deny(unsafe_code)]

//! Version-gated diagnostics decoding with a fixed per-document retention quota.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use kode_core::services::DocumentId;
use serde_json::Value;

use crate::error::LspError;
use crate::position::PositionCodec;
use crate::session::StampedDiagnostics;
use crate::stamp::AnalysisStamp;

use crate::features::Utf8Range;
use crate::features::position::decode_range;

/// Maximum number of diagnostics retained for one document.
pub const MAX_DIAGNOSTICS_PER_DOCUMENT: usize = 5_000;

/// One server diagnostic with a validated UTF-8 source range.
pub struct Diagnostic {
    range: Utf8Range,
    severity: Option<u32>,
    code: Option<String>,
    source: Option<String>,
    message: String,
    data: Option<Value>,
}

/// Bounded per-document store that accepts only exact active document versions.
pub struct DiagnosticsStore {
    documents: Mutex<HashMap<DocumentId, StoredDiagnostics>>,
}

struct StoredDiagnostics {
    stamp: AnalysisStamp,
    version: u64,
    diagnostics: Vec<Diagnostic>,
    truncated: bool,
}

impl Clone for Diagnostic {
    /// Copies the compact typed diagnostic and preserves opaque server data.
    fn clone(&self) -> Self {
        Self {
            range: self.range.clone(),
            severity: self.severity,
            code: self.code.clone(),
            source: self.source.clone(),
            message: self.message.clone(),
            data: self.data.clone(),
        }
    }
}

impl fmt::Debug for Diagnostic {
    /// Formats diagnostic metadata without printing server-provided messages or data.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Diagnostic")
            .field("range", &self.range)
            .field("severity", &self.severity)
            .field("code", &self.code)
            .field("source", &self.source)
            .field("message_bytes", &self.message.len())
            .field("has_data", &self.data.is_some())
            .finish()
    }
}

impl Diagnostic {
    /// Returns the validated UTF-8 diagnostic range.
    #[must_use]
    pub const fn range(&self) -> &Utf8Range {
        &self.range
    }

    /// Returns the optional LSP severity value.
    #[must_use]
    pub const fn severity(&self) -> Option<u32> {
        self.severity
    }

    /// Returns an optional stringified diagnostic code.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// Returns the optional provider name.
    #[must_use]
    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    /// Returns the server diagnostic message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns opaque diagnostic data for a later code-action request.
    #[must_use]
    pub const fn data(&self) -> Option<&Value> {
        self.data.as_ref()
    }
}

impl Default for DiagnosticsStore {
    /// Creates an empty bounded diagnostics map.
    fn default() -> Self {
        Self {
            documents: Mutex::new(HashMap::new()),
        }
    }
}

impl fmt::Debug for DiagnosticsStore {
    /// Reports tracked document and diagnostic counts without exposing messages.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let documents = lock_recover(&self.documents);
        let total = documents
            .values()
            .map(|stored| stored.diagnostics.len())
            .sum::<usize>();
        formatter
            .debug_struct("DiagnosticsStore")
            .field("documents", &documents.len())
            .field("diagnostics", &total)
            .finish()
    }
}

impl DiagnosticsStore {
    /// Replaces one document's diagnostics after exact stamp and version-monotonic validation.
    ///
    /// Servers such as gopls, clangd, pyright, and yaml-language-server often omit the optional
    /// LSP `version` field; those notifications attach to `active_version`, while explicitly older
    /// `Some(v < active_version)` notifications are dropped as stale.
    pub fn publish(
        &self,
        notification: &StampedDiagnostics,
        active_stamp: AnalysisStamp,
        active_uri: &str,
        active_version: u64,
        source: &str,
    ) -> Result<bool, LspError> {
        if notification.stamp != active_stamp
            || crate::codec::canonicalize_file_uri(&notification.params.uri)
                != crate::codec::canonicalize_file_uri(active_uri)
            || notification
                .params
                .version
                .is_some_and(|version| version < active_version)
        {
            return Ok(false);
        }
        let codec = PositionCodec::new(active_stamp.position_encoding);
        let count = notification
            .params
            .diagnostics
            .len()
            .min(MAX_DIAGNOSTICS_PER_DOCUMENT);
        let diagnostics = notification.params.diagnostics[..count]
            .iter()
            .map(|value| parse_diagnostic(value, source, codec))
            .collect::<Result<Vec<_>, _>>()?;
        let stored = StoredDiagnostics {
            stamp: active_stamp,
            version: active_version,
            diagnostics,
            truncated: notification.params.diagnostics.len() > count,
        };
        lock_recover(&self.documents).insert(active_stamp.document_id, stored);
        Ok(true)
    }

    /// Returns a cloned snapshot only when its stamp still matches the caller's active stamp.
    pub fn snapshot(
        &self,
        document_id: DocumentId,
        active_stamp: AnalysisStamp,
    ) -> Option<(u64, Vec<Diagnostic>, bool)> {
        let documents = lock_recover(&self.documents);
        let stored = documents.get(&document_id)?;
        if stored.stamp != active_stamp {
            return None;
        }
        Some((stored.version, stored.diagnostics.clone(), stored.truncated))
    }

    /// Removes diagnostics when a document closes or changes identity.
    pub fn clear(&self, document_id: DocumentId) -> bool {
        lock_recover(&self.documents).remove(&document_id).is_some()
    }
}

/// Parses one diagnostics value and converts its range through the negotiated codec.
fn parse_diagnostic(
    value: &Value,
    source: &str,
    codec: PositionCodec,
) -> Result<Diagnostic, LspError> {
    let range = value
        .get("range")
        .ok_or_else(|| LspError::Protocol("diagnostic range is missing".into()))?;
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .ok_or_else(|| LspError::Protocol("diagnostic message must be a string".into()))?
        .to_owned();
    let severity = match value.get("severity") {
        Some(severity) => Some(
            severity
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .ok_or_else(|| LspError::Protocol("diagnostic severity must fit u32".into()))?,
        ),
        None => None,
    };
    let code = match value.get("code") {
        Some(Value::String(code)) => Some(code.clone()),
        Some(Value::Number(code)) => Some(code.to_string()),
        Some(_) => {
            return Err(LspError::Protocol(
                "diagnostic code must be a string or number".into(),
            ));
        }
        None => None,
    };
    let source_name = match value.get("source") {
        Some(source) => Some(
            source
                .as_str()
                .ok_or_else(|| LspError::Protocol("diagnostic source must be a string".into()))?
                .to_owned(),
        ),
        None => None,
    };
    Ok(Diagnostic {
        range: decode_range(range, source, codec)?,
        severity,
        code,
        source: source_name,
        message,
        data: value.get("data").cloned(),
    })
}

/// Recovers poisoned diagnostic storage while keeping its last complete snapshot.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
