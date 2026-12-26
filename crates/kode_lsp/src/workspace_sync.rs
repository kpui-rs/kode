// @author kongweiguang
#![deny(unsafe_code)]

//! Document synchronization and UTF-8 source snapshots shared by LSP features.

mod changes;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use kode_core::services::DocumentId;

use crate::diagnostics::DiagnosticsStore;
use crate::error::LspError;
use crate::features::TextEdit;
use crate::protocol::{
    DidChangeIncrementalParams, DidChangeParams, DidCloseParams, DidOpenParams, DidSaveParams,
};
use crate::session::LspSession;
use crate::stamp::AnalysisStamp;
use crate::sync::{SyncEligibility, SyncIneligibilityReason};

use changes::apply_incremental_changes;

/// Source and identity snapshot used to decode one feature response.
pub struct LspDocumentSnapshot {
    stamp: AnalysisStamp,
    uri: String,
    text: Arc<str>,
    workspace_texts: HashMap<String, Arc<str>>,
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
        }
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

/// Workspace-level document lifecycle owner built on the stamped LSP session.
pub struct LspWorkspaceSync {
    session: Arc<LspSession>,
    state: Mutex<WorkspaceState>,
}

impl std::fmt::Debug for LspWorkspaceSync {
    /// Reports tracked document count without exposing source text or URIs.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = lock_recover(&self.state);
        formatter
            .debug_struct("LspWorkspaceSync")
            .field("server_generation", &state.server_generation)
            .field("documents", &state.documents.len())
            .finish_non_exhaustive()
    }
}

struct WorkspaceState {
    server_generation: u64,
    documents: HashMap<DocumentId, SyncDocument>,
    sources: HashMap<String, Arc<str>>,
}

struct SyncDocument {
    stamp: AnalysisStamp,
    uri: String,
    language_id: String,
    version: u64,
    text: Option<Arc<str>>,
    opened: bool,
    ineligible: Option<SyncIneligibilityReason>,
}

impl Clone for SyncDocument {
    /// Copies document metadata and shares the admitted immutable UTF-8 source.
    fn clone(&self) -> Self {
        Self {
            stamp: self.stamp,
            uri: self.uri.clone(),
            language_id: self.language_id.clone(),
            version: self.version,
            text: self.text.clone(),
            opened: self.opened,
            ineligible: self.ineligible,
        }
    }
}

impl LspWorkspaceSync {
    /// Creates a workspace synchronization owner for one shared LSP session.
    #[must_use]
    pub fn new(session: Arc<LspSession>) -> Self {
        let server_generation = session.server_generation();
        Self {
            session,
            state: Mutex::new(WorkspaceState {
                server_generation,
                documents: HashMap::new(),
                sources: HashMap::new(),
            }),
        }
    }

    /// Returns the session used for feature requests and lifecycle dispatch.
    #[must_use]
    pub fn session(&self) -> &Arc<LspSession> {
        &self.session
    }

    /// Opens a document after checking both production synchronization limits.
    pub fn did_open(
        &self,
        stamp: AnalysisStamp,
        uri: impl Into<String>,
        language_id: impl Into<String>,
        text: impl Into<String>,
    ) -> Result<SyncEligibility, LspError> {
        self.refresh_generation();
        let uri = uri.into();
        let language_id = language_id.into();
        let text = text.into();
        let mut state = lock_recover(&self.state);
        if state.documents.contains_key(&stamp.document_id)
            || state.documents.values().any(|document| document.uri == uri)
        {
            return Err(LspError::Protocol(
                "document identity or URI is already tracked".into(),
            ));
        }
        let eligibility = self.session.did_open(
            stamp,
            DidOpenParams {
                uri: uri.clone(),
                language_id: language_id.clone(),
                version: stamp.revision,
                text: text.clone(),
            },
        )?;
        let source = eligibility.is_eligible().then(|| Arc::<str>::from(text));
        if let Some(source) = &source {
            state.sources.insert(uri.clone(), Arc::clone(source));
        } else {
            state.sources.remove(&uri);
        }
        state.documents.insert(
            stamp.document_id,
            SyncDocument {
                stamp,
                uri,
                language_id,
                version: stamp.revision,
                text: source,
                opened: eligibility.is_eligible(),
                ineligible: eligibility.reason(),
            },
        );
        Ok(eligibility)
    }

    /// Sends a full replacement or opens a previously ineligible document when it becomes small.
    pub fn did_change_full(
        &self,
        stamp: AnalysisStamp,
        text: impl Into<String>,
    ) -> Result<SyncEligibility, LspError> {
        self.refresh_generation();
        let text = text.into();
        let document = self.document(stamp.document_id)?;
        if stamp.revision <= document.version {
            return Err(LspError::Protocol(
                "document revisions must increase for didChange".into(),
            ));
        }
        let eligibility = if document.opened {
            self.session.did_change(
                stamp,
                DidChangeParams {
                    uri: document.uri.clone(),
                    version: stamp.revision,
                    text: text.clone(),
                },
            )?
        } else {
            self.session.did_open(
                stamp,
                DidOpenParams {
                    uri: document.uri.clone(),
                    language_id: document.language_id.clone(),
                    version: stamp.revision,
                    text: text.clone(),
                },
            )?
        };
        self.update_document(document, stamp, eligibility, text);
        Ok(eligibility)
    }

    /// Applies UTF-8 edits locally and emits encoded ranged changes when the result is eligible.
    pub fn did_change_incremental(
        &self,
        stamp: AnalysisStamp,
        edits: &[TextEdit],
    ) -> Result<SyncEligibility, LspError> {
        self.refresh_generation();
        let document = self.document(stamp.document_id)?;
        if stamp.revision <= document.version {
            return Err(LspError::Protocol(
                "document revisions must increase for didChange".into(),
            ));
        }
        let old_text = document.text.as_deref().ok_or_else(|| {
            LspError::Protocol("incremental sync requires an eligible source snapshot".into())
        })?;
        let (text, changes) = apply_incremental_changes(old_text, edits, stamp.position_encoding)?;
        let eligibility = SyncEligibility::check(&text);
        if let Some(reason) = eligibility.reason() {
            let _ = self.session.did_change(
                stamp,
                DidChangeParams {
                    uri: document.uri.clone(),
                    version: stamp.revision,
                    text,
                },
            )?;
            self.update_document(document, stamp, eligibility, String::new());
            return Ok(SyncEligibility::Ineligible { reason });
        }
        if !document.opened {
            let opened = self.session.did_open(
                stamp,
                DidOpenParams {
                    uri: document.uri.clone(),
                    language_id: document.language_id.clone(),
                    version: stamp.revision,
                    text: text.clone(),
                },
            )?;
            self.update_document(document, stamp, opened, text);
            return Ok(opened);
        }
        let eligibility = self.session.did_change_incremental(
            stamp,
            DidChangeIncrementalParams {
                uri: document.uri.clone(),
                version: stamp.revision,
                changes,
            },
            &text,
        )?;
        self.update_document(document, stamp, eligibility, text);
        Ok(eligibility)
    }

    /// Sends `didSave` for an active synchronized document and optional admitted source text.
    pub fn did_save(&self, stamp: AnalysisStamp, text: Option<String>) -> Result<(), LspError> {
        self.refresh_generation();
        let document = self.document(stamp.document_id)?;
        if !document.opened {
            return Err(LspError::StampMismatch);
        }
        self.session.did_save(
            stamp,
            DidSaveParams {
                uri: document.uri,
                text,
            },
        )?;
        Ok(())
    }

    /// Closes an active document and releases its registered source snapshot.
    pub fn did_close(&self, stamp: AnalysisStamp) -> Result<bool, LspError> {
        self.refresh_generation();
        let document = self.document(stamp.document_id)?;
        let closed = self.session.did_close(
            stamp,
            DidCloseParams {
                uri: document.uri.clone(),
            },
        )?;
        let mut state = lock_recover(&self.state);
        state.documents.remove(&stamp.document_id);
        state.sources.remove(&document.uri);
        Ok(closed)
    }

    /// Registers immutable text for unopened workspace files used in response range conversion.
    pub fn register_text_snapshot(
        &self,
        uri: impl Into<String>,
        text: impl Into<Arc<str>>,
    ) -> Result<(), LspError> {
        let uri = uri.into();
        let mut state = lock_recover(&self.state);
        if state.documents.values().any(|document| document.uri == uri) {
            return Err(LspError::Protocol(
                "open document sources are owned by workspace synchronization".into(),
            ));
        }
        state.sources.insert(uri, text.into());
        Ok(())
    }

    /// Removes a source snapshot that is no longer available to response decoders.
    pub fn unregister_text_snapshot(&self, uri: &str) {
        lock_recover(&self.state).sources.remove(uri);
    }

    /// Returns the exact active text and source map for one eligible synchronized document.
    pub fn snapshot(&self, document_id: DocumentId) -> Result<LspDocumentSnapshot, LspError> {
        self.refresh_generation();
        let state = lock_recover(&self.state);
        let document = state
            .documents
            .get(&document_id)
            .ok_or(LspError::StampMismatch)?;
        if let Some(reason) = document.ineligible {
            return Err(LspError::SyncIneligible(reason));
        }
        let text = document.text.clone().ok_or(LspError::StampMismatch)?;
        Ok(LspDocumentSnapshot {
            stamp: document.stamp,
            uri: document.uri.clone(),
            text,
            workspace_texts: state.sources.clone(),
        })
    }

    /// Drains one pending stamped server diagnostic notification without blocking.
    pub fn try_diagnostics(&self) -> Result<Option<crate::StampedDiagnostics>, LspError> {
        self.session.try_diagnostics()
    }

    /// Drains all currently queued diagnostics through the bounded typed store.
    pub fn drain_diagnostics(&self, store: &DiagnosticsStore) -> Result<usize, LspError> {
        let mut published = 0_usize;
        while let Some(notification) = self.session.try_diagnostics()? {
            let Ok(document) = self.document(notification.stamp.document_id) else {
                continue;
            };
            if document.stamp != notification.stamp || document.uri != notification.params.uri {
                continue;
            }
            let Some(text) = document.text.as_deref() else {
                continue;
            };
            if store.publish(
                &notification,
                document.stamp,
                &document.uri,
                document.version,
                text,
            )? {
                published = published.saturating_add(1);
            }
        }
        Ok(published)
    }

    /// Refreshes local state after a server restart invalidates all session documents.
    fn refresh_generation(&self) {
        let generation = self.session.server_generation();
        let mut state = lock_recover(&self.state);
        if state.server_generation != generation {
            state.server_generation = generation;
            state.documents.clear();
            state.sources.clear();
        }
    }

    /// Clones one tracked document after verifying that its server generation is current.
    fn document(&self, document_id: DocumentId) -> Result<SyncDocument, LspError> {
        let state = lock_recover(&self.state);
        let document = state
            .documents
            .get(&document_id)
            .ok_or(LspError::StampMismatch)?;
        if document.stamp.server_generation != state.server_generation {
            return Err(LspError::StampMismatch);
        }
        Ok(document.clone())
    }

    /// Publishes the newest stamp, eligibility, version, and immutable admitted source locally.
    fn update_document(
        &self,
        mut document: SyncDocument,
        stamp: AnalysisStamp,
        eligibility: SyncEligibility,
        text: String,
    ) {
        document.stamp = stamp;
        document.version = stamp.revision;
        document.ineligible = eligibility.reason();
        if eligibility.is_eligible() {
            document.text = Some(Arc::<str>::from(text));
            document.opened = true;
        } else {
            document.text = None;
        }
        let mut state = lock_recover(&self.state);
        if let Some(source) = &document.text {
            state
                .sources
                .insert(document.uri.clone(), Arc::clone(source));
        } else {
            state.sources.remove(&document.uri);
        }
        state.documents.insert(stamp.document_id, document);
    }
}

/// Recovers a poisoned local lock while preserving the last complete source registry.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
