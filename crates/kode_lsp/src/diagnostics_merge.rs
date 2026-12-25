// @author kongweiguang
#![deny(unsafe_code)]

//! Dual-channel push (`publishDiagnostics`) + pull (`textDocument/diagnostic`) merger with dedup.

use std::collections::{HashMap, HashSet};

use crate::codec::canonicalize_file_uri;
use crate::protocol::{DiagnosticsParams, LspRange};

/// Typed diagnostic input for building [`DiagnosticsParams`] without exposing `serde_json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticInput {
    /// LSP encoded range.
    pub range: LspRange,
    /// Optional severity (`1` Error, `2` Warning, `3` Info, `4` Hint).
    pub severity: Option<u32>,
    /// Optional diagnostic code string.
    pub code: Option<String>,
    /// Optional source provider name.
    pub source: Option<String>,
    /// Human-readable message text.
    pub message: String,
}

impl DiagnosticsParams {
    /// Builds [`DiagnosticsParams`] from typed [`DiagnosticInput`] items without exposing `serde_json`.
    #[must_use]
    pub fn from_typed(uri: String, version: Option<u64>, items: Vec<DiagnosticInput>) -> Self {
        let diagnostics = items
            .into_iter()
            .map(|item| {
                let mut obj = serde_json::Map::new();
                obj.insert(
                    "range".to_owned(),
                    serde_json::json!({
                        "start": { "line": item.range.start.line, "character": item.range.start.character },
                        "end": { "line": item.range.end.line, "character": item.range.end.character }
                    }),
                );
                if let Some(severity) = item.severity {
                    obj.insert("severity".to_owned(), serde_json::json!(severity));
                }
                if let Some(code) = item.code {
                    obj.insert("code".to_owned(), serde_json::json!(code));
                }
                if let Some(source) = item.source {
                    obj.insert("source".to_owned(), serde_json::json!(source));
                }
                obj.insert("message".to_owned(), serde_json::json!(item.message));
                serde_json::Value::Object(obj)
            })
            .collect();
        Self {
            uri,
            version,
            diagnostics,
        }
    }
}

/// Lightweight diagnostic entry merged across push and pull LSP channels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MergedDiagnostic {
    /// LSP UTF-16 range.
    pub range: LspRange,
    /// LSP severity (`1` Error, `2` Warning, `3` Info, `4` Hint).
    pub severity: Option<u32>,
    /// Optional diagnostic code string.
    pub code: Option<String>,
    /// Optional source provider name (for example `rustc`).
    pub source: Option<String>,
    /// Human-readable message text.
    pub message: String,
}

#[derive(Clone, Debug)]
struct ChannelEntry {
    doc_version: Option<i32>,
    items: Vec<MergedDiagnostic>,
}

/// Merges push and pull diagnostics keyed by canonicalized `file://` URI with monotonic revision.
#[derive(Clone, Debug, Default)]
pub struct PushPullDiagnosticsStore {
    by_uri_push: HashMap<String, ChannelEntry>,
    by_uri_pull: HashMap<String, ChannelEntry>,
    revision: u64,
}

impl PushPullDiagnosticsStore {
    /// Creates an empty dual-channel store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the monotonic revision incremented on every accepted update.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Stores a `textDocument/publishDiagnostics` push batch under its canonical URI.
    pub fn update_push(
        &mut self,
        uri: &str,
        doc_version: Option<i32>,
        items: Vec<MergedDiagnostic>,
    ) {
        let key = canonicalize_file_uri(uri);
        self.by_uri_push.insert(
            key,
            ChannelEntry {
                doc_version,
                items,
            },
        );
        self.revision = self.revision.saturating_add(1);
    }

    /// Stores a `textDocument/diagnostic` pull report under its canonical URI.
    pub fn update_pull(
        &mut self,
        uri: &str,
        doc_version: Option<i32>,
        items: Vec<MergedDiagnostic>,
    ) {
        let key = canonicalize_file_uri(uri);
        self.by_uri_pull.insert(
            key,
            ChannelEntry {
                doc_version,
                items,
            },
        );
        self.revision = self.revision.saturating_add(1);
    }

    /// Clears both push and pull channels for `uri` (e.g., on `didClose`).
    pub fn clear_uri(&mut self, uri: &str) {
        let key = canonicalize_file_uri(uri);
        let removed_push = self.by_uri_push.remove(&key).is_some();
        let removed_pull = self.by_uri_pull.remove(&key).is_some();
        if removed_push || removed_pull {
            self.revision = self.revision.saturating_add(1);
        }
    }

    /// Returns deduplicated diagnostics merging push and pull channels for `uri`.
    #[must_use]
    pub fn merged_for_uri(&self, uri: &str) -> Vec<MergedDiagnostic> {
        let key = canonicalize_file_uri(uri);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        if let Some(push) = self.by_uri_push.get(&key) {
            for item in &push.items {
                if seen.insert(item.clone()) {
                    out.push(item.clone());
                }
            }
        }
        if let Some(pull) = self.by_uri_pull.get(&key) {
            for item in &pull.items {
                if seen.insert(item.clone()) {
                    out.push(item.clone());
                }
            }
        }
        out
    }

    /// Returns `(error_count, warning_count)` for `uri`.
    #[must_use]
    pub fn counts_for_uri(&self, uri: &str) -> (usize, usize) {
        let mut errors = 0_usize;
        let mut warnings = 0_usize;
        for d in self.merged_for_uri(uri) {
            match d.severity {
                Some(1) => errors += 1,
                Some(2) => warnings += 1,
                _ => {}
            }
        }
        (errors, warnings)
    }

    /// Returns the newest document version observed for `uri`, if reported.
    #[must_use]
    pub fn latest_version(&self, uri: &str) -> Option<i32> {
        let key = canonicalize_file_uri(uri);
        let p1 = self.by_uri_push.get(&key).and_then(|e| e.doc_version);
        let p2 = self.by_uri_pull.get(&key).and_then(|e| e.doc_version);
        match (p1, p2) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}
