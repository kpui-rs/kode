// @author kongweiguang
#![deny(unsafe_code)]

//! Immutable document and workspace source snapshots passed to LSP feature requests.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::stamp::AnalysisStamp;

/// Source and identity snapshot used to decode one feature response.
pub struct LspDocumentSnapshot {
    stamp: AnalysisStamp,
    uri: String,
    text: Arc<str>,
    workspace_texts: HashMap<String, Arc<str>>,
    workspace_roots: Vec<PathBuf>,
}

impl std::fmt::Debug for LspDocumentSnapshot {
    /// Shows the active identity and source size without printing document contents.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LspDocumentSnapshot")
            .field("stamp", &self.stamp)
            .field("uri", &self.uri)
            .field("text_bytes", &self.text.len())
            .finish_non_exhaustive()
    }
}

impl LspDocumentSnapshot {
    /// Builds a snapshot for one synchronized open document and optional peer URI texts.
    #[must_use]
    pub fn from_parts(
        stamp: AnalysisStamp,
        uri: impl Into<String>,
        text: impl Into<Arc<str>>,
        extra_sources: impl IntoIterator<Item = (String, Arc<str>)>,
    ) -> Self {
        let uri = uri.into();
        let text = text.into();
        let mut workspace_texts = HashMap::new();
        workspace_texts.insert(uri.clone(), Arc::clone(&text));
        for (k, v) in extra_sources {
            workspace_texts.insert(k, v);
        }
        Self {
            stamp,
            uri,
            text,
            workspace_texts,
            workspace_roots: Vec::new(),
        }
    }

    /// Attaches canonical workspace root boundaries used when decoding closed files from disk.
    #[must_use]
    pub fn with_workspace_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.workspace_roots = roots;
        self
    }

    /// Returns configured workspace root directories constraining disk fallbacks.
    #[must_use]
    pub fn workspace_roots(&self) -> &[PathBuf] {
        &self.workspace_roots
    }

    /// Returns the complete identity captured by the workspace synchronization layer.
    #[must_use]
    pub const fn stamp(&self) -> AnalysisStamp {
        self.stamp
    }

    /// Returns the server-facing document URI.
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// Returns the UTF-8 source used to interpret server positions.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Resolves one registered workspace URI to its immutable UTF-8 snapshot.
    #[must_use]
    pub fn text_for_uri(&self, uri: &str) -> Option<&str> {
        self.workspace_texts.get(uri).map(AsRef::as_ref)
    }

    /// Clones the immutable active source for a request-owned decoder.
    pub(crate) fn source(&self) -> Arc<str> {
        Arc::clone(&self.text)
    }

    /// Clones the immutable workspace source map for response decoding.
    pub(crate) fn workspace_texts(&self) -> HashMap<String, Arc<str>> {
        self.workspace_texts.clone()
    }
}
