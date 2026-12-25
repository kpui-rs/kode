// @author kongweiguang
#![deny(unsafe_code)]

//! Thin workbench coordinator bridging Wave 9 `kode_lsp` intelligence into `kode`.

use std::path::Path;
use std::time::Instant;

use kode_core::services::WorkspaceTrust;
use kode_lsp::{
    CompletionEditItem, CompletionEditMode, CompletionPopupState, CompletionSuppressed,
    CompletionTransaction, Diagnostic, DiagnosticSpan, DiagnosticUnderlineKind, DiscoveredServer,
    FencedValue, HoverCardModel, HoverDwellKey, HoverDwellTracker, HoverDwellTrigger, HoverResult,
    LocationLink, LspLaunchDecision, LspPillInput, LspServerConfig, LspStatusPill, LspTrustGate,
    LspTrustPrompt, NavHistory, NavLocation, RequestFence, RequestFenceTracker, RequestSlot,
    StaleField, diagnostics_at_position, discover_lsp_servers, format_hover_card,
    project_line_diagnostic_spans,
};
use kpui::prelude::{StyleId, TextHighlight, TextHighlightKind};

/// Active hover popup state pinned to an editor anchor rect and dwell generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveHoverPopup {
    pub(crate) card: HoverCardModel,
    pub(crate) anchor_x: i32,
    pub(crate) anchor_y: i32,
    pub(crate) generation: u64,
}

/// Self-contained Wave 9 LSP UI state ready to embed in `WorkbenchState` / controller.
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
    pub(crate) fn set_runtime_status(
        &mut self,
        running: bool,
        indexing: bool,
        fault: Option<String>,
    ) {
        self.server_running = running;
        self.indexing = indexing;
        self.last_fault = fault;
    }

    /// Records a workspace switch, advancing `workspace_gen` and clearing stale popups/history.
    pub(crate) fn on_workspace_switched(&mut self) {
        let _ = self.fences.bump_workspace();
        self.nav.clear();
        self.pending_trust_prompt = None;
        self.close_popups();
    }

    /// Records an LSP server restart generation change and drops all in-flight responses.
    pub(crate) fn on_server_restarted(&mut self, new_generation: u64) {
        self.fences.set_server_generation(new_generation);
        self.close_popups();
    }

    /// Synchronizes active tab URI and version for 5-tuple staleness fencing.
    pub(crate) fn on_document_changed(&mut self, uri: impl Into<String>, version: u64) {
        self.fences.set_active_document(uri, version);
        let _ = self.dwell.cancel();
        self.active_hover = None;
    }

    /// Begins a fenced LSP request for one feature slot, superseding earlier in-flight work.
    pub(crate) fn begin_request(&mut self, slot: RequestSlot) -> RequestFence {
        self.fences.begin_request(slot)
    }

    /// Accepts a fenced LSP response only when all 5 tuple components remain current.
    pub(crate) fn accept_fenced<T>(
        &self,
        slot: RequestSlot,
        response: FencedValue<T>,
    ) -> Result<T, StaleField> {
        self.fences.accept(slot, response)
    }

    /// Updates the 500ms pointer dwell tracker for automatic hover tooltips.
    pub(crate) fn on_pointer_moved(&mut self, key: HoverDwellKey, now: Instant) -> u64 {
        self.dwell.pointer_moved(key, now)
    }

    /// Polls whether the 500ms hover dwell deadline has elapsed for the current pointer target.
    pub(crate) fn poll_hover_due(&mut self, now: Instant) -> Option<HoverDwellTrigger> {
        self.dwell.poll_due(now)
    }

    /// Displays a hover card when both dwell generation and diagnostics/content remain valid.
    pub(crate) fn show_hover_result(
        &mut self,
        key: HoverDwellKey,
        generation: u64,
        hover: Option<&HoverResult>,
        diagnostics: &[Diagnostic],
        line: usize,
        utf8_col: usize,
        anchor: (i32, i32),
    ) -> bool {
        if !self.dwell.accept_result(key, generation) {
            return false;
        }
        let diag_hits = diagnostics_at_position(diagnostics, line, utf8_col);
        let Some(card) = format_hover_card(hover, &diag_hits) else {
            self.active_hover = None;
            return false;
        };
        self.active_hover = Some(ActiveHoverPopup {
            card,
            anchor_x: anchor.0,
            anchor_y: anchor.1,
            generation,
        });
        true
    }

    /// Returns the active hover tooltip model, if visible.
    pub(crate) const fn active_hover(&self) -> Option<&ActiveHoverPopup> {
        self.active_hover.as_ref()
    }

    /// Opens the completion popup while suppressing it during active IME composition.
    pub(crate) fn open_completion(
        &mut self,
        document_version: u64,
        items: Vec<CompletionEditItem>,
        ime_composing: bool,
    ) -> Result<(), CompletionSuppressed> {
        self.completion
            .open(document_version, items, ime_composing)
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

    /// Exposes mutable completion popup state for selection and filter updates.
    pub(crate) const fn completion_mut(&mut self) -> &mut CompletionPopupState {
        &mut self.completion
    }

    /// Records a `F12` / `Ctrl+Click` Go-to-Definition jump and returns the destination.
    pub(crate) fn jump_to_definition(
        &mut self,
        from: NavLocation,
        link: &LocationLink,
    ) -> NavLocation {
        let target = NavLocation::from_location_link(link);
        self.nav.record_and_jump(from, target)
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

/// Projects active diagnostics on one visible line into KPUI `TextHighlight` decorations.
///
/// Errors emit red `TextHighlightKind::Squiggle` ranges and warnings/info emit
/// `TextHighlightKind::Underline` ranges aligned to UTF-8 scalar boundaries.
pub(crate) fn diagnostic_highlights_for_line(
    line_text: &str,
    line_index: usize,
    diagnostics: &[Diagnostic],
    error_style: StyleId,
    warning_style: StyleId,
    max_spans: usize,
) -> Vec<TextHighlight> {
    let spans: Vec<DiagnosticSpan> =
        project_line_diagnostic_spans(line_text, line_index, diagnostics, max_spans);
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        let (Ok(start), Ok(end)) = (u32::try_from(span.start_byte), u32::try_from(span.end_byte))
        else {
            continue;
        };
        let (kind, style) = match span.kind {
            DiagnosticUnderlineKind::Squiggle => (TextHighlightKind::Squiggle, error_style),
            DiagnosticUnderlineKind::Underline
            | DiagnosticUnderlineKind::Info
            | DiagnosticUnderlineKind::Hint => (TextHighlightKind::Underline, warning_style),
        };
        if let Ok(hl) = TextHighlight::new_checked(start, end, style, kind) {
            out.push(hl);
        }
    }
    out
}
