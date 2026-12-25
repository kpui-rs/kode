// @author kongweiguang
#![deny(unsafe_code)]

//! Thin workbench coordinator bridging Wave 9 `kode_lsp` intelligence into `kode`.

use std::path::Path;
use std::time::Instant;

use kode_core::services::WorkspaceTrust;
use kode_lsp::{
    CompletionEditMode, CompletionPopupState, CompletionSuppressed, CompletionTransaction,
    DiscoveredServer, HoverCardModel, HoverDwellTracker, HoverDwellTrigger, LspLaunchDecision,
    LspPillInput, LspServerConfig, LspStatusPill, LspTrustGate, LspTrustPrompt, NavHistory,
    NavLocation, RequestFenceTracker, discover_lsp_servers,
};

/// Runtime status transition published into the clickable statusbar LSP pill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LspRuntimeStatus {
    Idle,
    Running,
    Failed(String),
}

/// Active hover popup state pinned to an editor anchor rect and dwell generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveHoverPopup {
    pub(crate) card: HoverCardModel,
    pub(crate) anchor_x: i32,
    pub(crate) anchor_y: i32,
    pub(crate) generation: u64,
}

/// Self-contained Wave 9 LSP UI state embedded in `WorkbenchState`.
#[derive(Clone, Debug)]
pub(crate) struct LspBridge {
    trust_gate: LspTrustGate,
    fences: RequestFenceTracker,
    dwell: HoverDwellTracker,
    nav: NavHistory,
    completion: CompletionPopupState,
    discovered: Vec<DiscoveredServer>,
    pending_trust_prompt: Option<LspTrustPrompt>,
    active_hover: Option<ActiveHoverPopup>,
    active_server_name: Option<String>,
    server_running: bool,
    indexing: bool,
    last_fault: Option<String>,
}

impl LspBridge {
    /// Creates a new bridge starting in the caller's workspace trust posture.
    pub(crate) fn new(trust: WorkspaceTrust) -> Self {
        Self {
            trust_gate: LspTrustGate::new(trust),
            fences: RequestFenceTracker::new(),
            dwell: HoverDwellTracker::default(),
            nav: NavHistory::default(),
            completion: CompletionPopupState::new(),
            discovered: Vec::new(),
            pending_trust_prompt: None,
            active_hover: None,
            active_server_name: None,
            server_running: false,
            indexing: false,
            last_fault: None,
        }
    }

    /// Discovers `rust-analyzer` and custom `lsp.servers` entries without spawning any binary.
    pub(crate) fn refresh_discovery(&mut self, custom_servers: &[LspServerConfig]) {
        self.discovered = discover_lsp_servers(custom_servers);
        if self.active_server_name.is_none() {
            self.active_server_name = self
                .discovered
                .first()
                .map(|server| server.server_name.clone());
        }
    }

    /// Returns the name of the first discovered LSP server, if any.
    pub(crate) fn first_discovered_name(&self) -> Option<String> {
        self.discovered
            .first()
            .map(|server| server.server_name.clone())
    }

    /// Evaluates whether the first matching discovered server may be spawned for `workspace_root`.
    ///
    /// Never launches an external binary automatically; stores `pending_trust_prompt` whenever
    /// trust or per-binary path consent is missing.
    pub(crate) fn request_server_launch(
        &mut self,
        server_name: &str,
        workspace_root: &Path,
    ) -> Option<DiscoveredServer> {
        let server = self
            .discovered
            .iter()
            .find(|entry| entry.server_name == server_name)?
            .clone();
        match self.trust_gate.authorize_spawn(&server, workspace_root) {
            LspLaunchDecision::Allowed(allowed) => {
                self.pending_trust_prompt = None;
                self.active_server_name = Some(allowed.server_name.clone());
                Some(allowed)
            }
            LspLaunchDecision::NeedsConsent(prompt)
            | LspLaunchDecision::WorkspaceUntrusted(prompt) => {
                self.pending_trust_prompt = Some(prompt);
                None
            }
            _ => None,
        }
    }

    /// Records explicit user consent from the trust dialog and returns the approved server.
    pub(crate) fn approve_pending_prompt(&mut self) -> Option<DiscoveredServer> {
        let prompt = self.pending_trust_prompt.take()?;
        self.trust_gate.set_trust(WorkspaceTrust::Trusted);
        self.trust_gate.grant_consent(&prompt);
        self.discovered
            .iter()
            .find(|server| {
                server.server_name == prompt.server_name
                    && server.resolved_path == prompt.resolved_path
            })
            .cloned()
    }

    /// Dismisses the pending trust consent dialog without launching any binary.
    pub(crate) fn dismiss_trust_prompt(&mut self) {
        self.pending_trust_prompt = None;
    }

    /// Returns the currently displayed binary trust consent prompt, if any.
    pub(crate) const fn pending_trust_prompt(&self) -> Option<&LspTrustPrompt> {
        self.pending_trust_prompt.as_ref()
    }

    /// Propagates workspace trust updates and clears consent on revocation.
    pub(crate) fn set_trust(&mut self, trust: WorkspaceTrust) {
        self.trust_gate.set_trust(trust);
        if trust == WorkspaceTrust::Untrusted {
            self.server_running = false;
            self.indexing = false;
            self.close_popups();
        }
    }

    /// Updates runtime status flags surfaced by the clickable statusbar LSP pill.
    pub(crate) fn set_runtime_status(&mut self, status: LspRuntimeStatus) {
        match status {
            LspRuntimeStatus::Idle => {
                self.server_running = false;
                self.indexing = false;
                self.last_fault = None;
            }
            LspRuntimeStatus::Running => {
                self.server_running = true;
                self.indexing = false;
                self.last_fault = None;
            }
            LspRuntimeStatus::Failed(reason) => {
                self.server_running = false;
                self.indexing = false;
                self.last_fault = Some(reason);
            }
        }
    }

    /// Records a workspace switch, advancing `workspace_gen` and clearing stale popups/history.
    pub(crate) fn on_workspace_switched(&mut self) {
        let _ = self.fences.bump_workspace();
        self.nav.clear();
        self.pending_trust_prompt = None;
        self.discovered.clear();
        self.active_server_name = None;
        self.server_running = false;
        self.indexing = false;
        self.last_fault = None;
        self.close_popups();
    }

    /// Synchronizes active tab URI and version for 5-tuple staleness fencing.
    pub(crate) fn on_document_changed(&mut self, uri: impl Into<String>, version: u64) {
        self.fences.set_active_document(uri, version);
        let _ = self.dwell.cancel();
        self.active_hover = None;
    }

    /// Polls whether the 500ms hover dwell deadline has elapsed for the current pointer target.
    pub(crate) fn poll_hover_due(&mut self, now: Instant) -> Option<HoverDwellTrigger> {
        self.dwell.poll_due(now)
    }

    /// Returns the active hover tooltip model, if visible.
    pub(crate) const fn active_hover(&self) -> Option<&ActiveHoverPopup> {
        self.active_hover.as_ref()
    }

    /// Applies the selected completion item atomically (primary + `additionalTextEdits`).
    pub(crate) fn accept_completion(
        &mut self,
        source: &str,
        actual_version: u64,
        ime_composing: bool,
        mode: CompletionEditMode,
    ) -> Result<CompletionTransaction, CompletionSuppressed> {
        self.completion
            .accept_selected(source, actual_version, ime_composing, mode)
    }

    /// Exposes the completion popup state for overlay rendering and arrow/filter actions.
    pub(crate) const fn completion(&self) -> &CompletionPopupState {
        &self.completion
    }

    /// Updates completion selection before accepting a clicked row index.
    pub(crate) fn select_completion_row(&mut self, index: usize) {
        self.completion.select_index(index);
    }

    /// Handles `Alt+Left` back navigation.
    pub(crate) fn navigate_back(&mut self, current: NavLocation) -> Option<NavLocation> {
        self.nav.navigate_back(current)
    }

    /// Handles `Alt+Right` forward navigation.
    pub(crate) fn navigate_forward(&mut self, current: NavLocation) -> Option<NavLocation> {
        self.nav.navigate_forward(current)
    }

    /// Dismisses transient hover and completion popups (for example on `Esc` or tab switch).
    pub(crate) fn close_popups(&mut self) {
        let _ = self.dwell.cancel();
        self.active_hover = None;
        self.completion.close();
    }

    /// Builds the clickable statusbar pill summary for the current LSP runtime state.
    pub(crate) fn status_pill(&self, errors: usize, warnings: usize) -> LspStatusPill {
        LspStatusPill::from_input(LspPillInput {
            trusted: self.trust_gate.trust() == WorkspaceTrust::Trusted,
            running: self.server_running,
            indexing: self.indexing,
            fault: self.last_fault.as_deref(),
            server_name: self.active_server_name.as_deref(),
            errors,
            warnings,
        })
    }
}
