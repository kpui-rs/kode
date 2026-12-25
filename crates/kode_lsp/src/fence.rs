// @author kongweiguang
#![deny(unsafe_code)]

//! Five-tuple staleness fencing: `(workspace_gen, server_gen, uri, version, req_id)`.

use std::collections::BTreeMap;

use crate::stamp::AnalysisStamp;

/// Which component of a 5-tuple request fence invalidated an incoming LSP response.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StaleField {
    /// The workspace switched or reopened after the request was issued.
    WorkspaceGen,
    /// The language server restarted or changed process generation.
    ServerGen,
    /// The active document URI changed (for example due to a tab switch).
    Uri,
    /// The document version changed due to an edit.
    Version,
    /// A newer request superseded this request identifier in the same slot.
    ReqId,
}

/// Complete 5-tuple freshness token attached to every LSP request and response.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequestFence {
    workspace_gen: u64,
    server_gen: u64,
    uri: String,
    version: u64,
    req_id: u64,
}

impl RequestFence {
    /// Builds a 5-tuple fence explicitly.
    #[must_use]
    pub fn new(
        workspace_gen: u64,
        server_gen: u64,
        uri: impl Into<String>,
        version: u64,
        req_id: u64,
    ) -> Self {
        Self {
            workspace_gen,
            server_gen,
            uri: uri.into(),
            version,
            req_id,
        }
    }

    /// Derives a 5-tuple fence directly from an existing [`AnalysisStamp`].
    #[must_use]
    pub fn from_stamp(
        workspace_gen: u64,
        uri: impl Into<String>,
        req_id: u64,
        stamp: AnalysisStamp,
    ) -> Self {
        Self {
            workspace_gen,
            server_gen: stamp.server_generation,
            uri: uri.into(),
            version: stamp.revision,
            req_id,
        }
    }

    /// Returns the workspace generation.
    #[must_use]
    pub const fn workspace_gen(&self) -> u64 {
        self.workspace_gen
    }

    /// Returns the LSP server process generation.
    #[must_use]
    pub const fn server_gen(&self) -> u64 {
        self.server_gen
    }

    /// Returns the document URI.
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// Returns the document version captured at dispatch time.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Returns the monotonic request identifier within its slot.
    #[must_use]
    pub const fn req_id(&self) -> u64 {
        self.req_id
    }

    /// Compares every component against `active` and returns the first mismatching field.
    pub fn validate_against(&self, active: &Self) -> Result<(), StaleField> {
        if self.workspace_gen != active.workspace_gen {
            return Err(StaleField::WorkspaceGen);
        }
        if self.server_gen != active.server_gen {
            return Err(StaleField::ServerGen);
        }
        if self.uri != active.uri {
            return Err(StaleField::Uri);
        }
        if self.version != active.version {
            return Err(StaleField::Version);
        }
        if self.req_id != active.req_id {
            return Err(StaleField::ReqId);
        }
        Ok(())
    }
}

/// Response payload tagged with the exact 5-tuple fence that dispatched the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FencedValue<T> {
    fence: RequestFence,
    value: T,
}

impl<T> FencedValue<T> {
    /// Attaches a request fence to an incoming response value.
    #[must_use]
    pub const fn new(fence: RequestFence, value: T) -> Self {
        Self { fence, value }
    }

    /// Returns the fence captured when the request was issued.
    #[must_use]
    pub const fn fence(&self) -> &RequestFence {
        &self.fence
    }

    /// Borrows the payload only when every component of the 5-tuple matches `active`.
    pub fn accept_for(&self, active: &RequestFence) -> Result<&T, StaleField> {
        self.fence.validate_against(active)?;
        Ok(&self.value)
    }

    /// Unwraps the payload only when every component of the 5-tuple matches `active`.
    pub fn into_for(self, active: &RequestFence) -> Result<T, StaleField> {
        self.fence.validate_against(active)?;
        Ok(self.value)
    }
}

/// Logical feature channel whose in-flight requests supersede one another independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum RequestSlot {
    /// Hover tooltip lookup (`Ctrl+K Ctrl+I` or pointer dwell).
    Hover,
    /// Completion popup request (`Ctrl+Space`).
    Completion,
    /// Go-to-definition lookup (`F12` or `Ctrl+Click`).
    Definition,
    /// Active document diagnostics projection.
    Diagnostics,
    /// Document or range formatting request.
    Formatting,
    /// Full semantic tokens request.
    SemanticTokens,
}

/// Tracks active context and latest request IDs per [`RequestSlot`] for deterministic dropping.
#[derive(Clone, Debug)]
pub struct RequestFenceTracker {
    workspace_gen: u64,
    server_gen: u64,
    active_uri: String,
    active_version: u64,
    next_req_id: u64,
    latest_per_slot: BTreeMap<RequestSlot, RequestFence>,
}

impl Default for RequestFenceTracker {
    /// Initializes generations at `1` with no active document.
    fn default() -> Self {
        Self::new()
    }
}

impl RequestFenceTracker {
    /// Creates a new tracker with monotonic generation counters starting at `1`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            workspace_gen: 1,
            server_gen: 1,
            active_uri: String::new(),
            active_version: 0,
            next_req_id: 1,
            latest_per_slot: BTreeMap::new(),
        }
    }

    /// Returns the current workspace generation.
    #[must_use]
    pub const fn workspace_gen(&self) -> u64 {
        self.workspace_gen
    }

    /// Returns the current server generation.
    #[must_use]
    pub const fn server_gen(&self) -> u64 {
        self.server_gen
    }

    /// Returns the active document URI.
    #[must_use]
    pub fn active_uri(&self) -> &str {
        &self.active_uri
    }

    /// Returns the active document version.
    #[must_use]
    pub const fn active_version(&self) -> u64 {
        self.active_version
    }

    /// Advances the workspace generation and invalidates all outstanding feature slots.
    pub fn bump_workspace(&mut self) -> u64 {
        self.workspace_gen = self.workspace_gen.saturating_add(1);
        self.latest_per_slot.clear();
        self.workspace_gen
    }

    /// Synchronizes the server process generation and drops superseded slots when it changes.
    pub fn set_server_generation(&mut self, server_gen: u64) {
        if self.server_gen != server_gen {
            self.server_gen = server_gen;
            self.latest_per_slot.clear();
        }
    }

    /// Updates the active document URI and version (tab switch or edit).
    pub fn set_active_document(&mut self, uri: impl Into<String>, version: u64) {
        self.active_uri = uri.into();
        self.active_version = version;
    }

    /// Allocates and records a fresh 5-tuple fence for one feature slot, superseding prior work.
    pub fn begin_request(&mut self, slot: RequestSlot) -> RequestFence {
        let req_id = self.next_req_id;
        self.next_req_id = self.next_req_id.saturating_add(1);
        let fence = RequestFence::new(
            self.workspace_gen,
            self.server_gen,
            self.active_uri.clone(),
            self.active_version,
            req_id,
        );
        self.latest_per_slot.insert(slot, fence.clone());
        fence
    }

    /// Invalidates any pending response for `slot` without changing document identity.
    pub fn cancel_slot(&mut self, slot: RequestSlot) {
        self.latest_per_slot.remove(&slot);
    }

    /// Validates `incoming` against both the latest slot fence and live tracker context.
    pub fn validate(&self, slot: RequestSlot, incoming: &RequestFence) -> Result<(), StaleField> {
        let Some(latest) = self.latest_per_slot.get(&slot) else {
            return Err(StaleField::ReqId);
        };
        let live = RequestFence::new(
            self.workspace_gen,
            self.server_gen,
            self.active_uri.clone(),
            self.active_version,
            latest.req_id,
        );
        incoming.validate_against(&live)
    }

    /// Consumes a fenced response only when all 5 components remain current.
    pub fn accept<T>(&self, slot: RequestSlot, response: FencedValue<T>) -> Result<T, StaleField> {
        self.validate(slot, response.fence())?;
        Ok(response.value)
    }
}
