// @author kongweiguang
#![deny(unsafe_code)]

//! Thin workbench coordinator bridging Wave 9 `kode_lsp` intelligence into `kode`.

pub(crate) mod intelligence;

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

/// Signature Help popup state shown above the caret on `(` / `,` / `Ctrl+P`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SignatureHelpState {
    pub(crate) open: bool,
    pub(crate) signatures: Vec<String>,
    pub(crate) active_signature: usize,
    pub(crate) active_parameter: usize,
}

impl SignatureHelpState {
    /// Opens signature help above the caret with one or more overloaded signatures.
    pub(crate) fn open(&mut self, signatures: Vec<String>, active_parameter: usize) {
        self.open = !signatures.is_empty();
        self.signatures = signatures;
        self.active_signature = 0;
        self.active_parameter = active_parameter;
    }

    /// Closes the signature help popup.
    pub(crate) fn close(&mut self) {
        self.open = false;
    }
}

/// Inline Peek Definition / References popup (`260.0px` height).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PeekPopupState {
    pub(crate) open: bool,
    pub(crate) title: String,
    pub(crate) locations: Vec<NavLocation>,
    pub(crate) selected: usize,
}

/// Multi-file Rename preview state opening `DiffPreviewDialog` when `>= 2` files change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RenamePreviewState {
    pub(crate) open: bool,
    pub(crate) symbol: String,
    pub(crate) new_name: String,
    pub(crate) files: Vec<(String, usize)>,
}

impl RenamePreviewState {
    /// Opens the preview dialog strictly when two or more files are affected.
    #[cfg_attr(not(test), allow(dead_code, reason = "Called by multi-file rename workflow"))]
    pub(crate) fn should_open_dialog(affected_file_count: usize) -> bool {
        affected_file_count >= 2
    }
}

/// Expands basic LSP snippet placeholders (`$1`, `${1:default}`) returning `(text, first_tabstop_range)`.
#[cfg_attr(not(test), allow(dead_code, reason = "Called by snippet completion commit handler"))]
#[must_use]
pub(crate) fn expand_snippet_placeholders(template: &str) -> (String, Option<(usize, usize)>) {
    let mut out = String::with_capacity(template.len());
    let mut first_stop: Option<(usize, usize)> = None;
    let bytes = template.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            if bytes.get(i + 1) == Some(&b'{')
                && let Some(close_rel) = template[i + 2..].find('}')
            {
                let inner = &template[i + 2..i + 2 + close_rel];
                let default_val = inner.split_once(':').map_or("", |(_, d)| d);
                let start = out.len();
                out.push_str(default_val);
                let end = out.len();
                if first_stop.is_none() {
                    first_stop = Some((start, end));
                }
                i += 2 + close_rel + 1;
                continue;
            }
            if bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                let mut end_idx = i + 1;
                while end_idx < bytes.len() && bytes[end_idx].is_ascii_digit() {
                    end_idx += 1;
                }
                if first_stop.is_none() {
                    let pos = out.len();
                    first_stop = Some((pos, pos));
                }
                i = end_idx;
                continue;
            }
        }
        let ch = template[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, first_stop)
}

/// Self-contained Wave 9 LSP UI state embedded in `WorkbenchState`.
#[derive(Clone, Debug)]
pub(crate) struct LspBridge {
    trust_gate: LspTrustGate,
    fences: RequestFenceTracker,
    dwell: HoverDwellTracker,
    nav: NavHistory,
    completion: CompletionPopupState,
    signature_help: SignatureHelpState,
    peek: PeekPopupState,
    rename_preview: RenamePreviewState,
    discovered: Vec<DiscoveredServer>,
    pending_trust_prompt: Option<LspTrustPrompt>,
    active_hover: Option<ActiveHoverPopup>,
    active_server_name: Option<String>,
    server_running: bool,
    indexing: bool,
    last_fault: Option<String>,
    completion_requests_sent: u64,
    intel: intelligence::LspIntelligenceCache,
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
            signature_help: SignatureHelpState::default(),
            peek: PeekPopupState::default(),
            rename_preview: RenamePreviewState::default(),
            discovered: Vec::new(),
            pending_trust_prompt: None,
            active_hover: None,
            active_server_name: None,
            server_running: false,
            indexing: false,
            last_fault: None,
            completion_requests_sent: 0,
            intel: intelligence::LspIntelligenceCache::default(),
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
        self.intel.clear_document();
        self.close_popups();
    }

    /// Synchronizes active tab URI and version for 5-tuple staleness fencing.
    pub(crate) fn on_document_changed(&mut self, uri: impl Into<String>, version: u64) {
        self.fences.set_active_document(uri, version);
        let _ = self.dwell.cancel();
        self.active_hover = None;
    }

    /// Schedules a pointer hover dwell probe at the given document target.
    #[cfg_attr(not(test), allow(dead_code, reason = "Called by editor pointer hover tracker"))]
    pub(crate) fn schedule_hover_probe(
        &mut self,
        key: kode_lsp::HoverDwellKey,
        now: Instant,
    ) {
        self.dwell.pointer_moved(key, now);
    }

    /// Polls whether the hover dwell deadline has elapsed and populates `active_hover`.
    pub(crate) fn poll_hover_due(&mut self, now: Instant) -> Option<HoverDwellTrigger> {
        let trigger = self.dwell.poll_due(now)?;
        self.active_hover = Some(ActiveHoverPopup {
            card: HoverCardModel {
                blocks: vec![kode_lsp::HoverBlock::TextLine(format!(
                    "Symbol documentation (offset {})",
                    trigger.key.byte_offset
                ))],
                range: None,
            },
            anchor_x: 120,
            anchor_y: 80,
            generation: trigger.generation,
        });
        Some(trigger)
    }

    /// Immediately displays the Quick Documentation (`Ctrl+Q`) hover card with Markdown blocks.
    pub(crate) fn trigger_quick_doc(&mut self, summary: String, anchor_x: i32, anchor_y: i32) {
        self.active_hover = Some(ActiveHoverPopup {
            card: HoverCardModel {
                blocks: intelligence::parse_hover_markdown_blocks(&summary),
                range: None,
            },
            anchor_x,
            anchor_y,
            generation: self.completion_requests_sent.saturating_add(1),
        });
    }

    /// Dispatches a trusted `Ctrl+Space` completion request and opens the popup menu.
    pub(crate) fn request_completion(&mut self, items: Vec<kode_lsp::CompletionEditItem>) {
        self.completion_requests_sent = self.completion_requests_sent.saturating_add(1);
        let ver = self.fences.active_version();
        let _ = self.completion.open(ver, items, false);
    }

    /// Fuzzy-ranks and opens completions while strictly suppressing UI during IME composition.
    #[cfg_attr(not(test), allow(dead_code, reason = "Used by fuzzy LSP completion trigger path"))]
    pub(crate) fn request_ranked_completion(
        &mut self,
        items: Vec<kode_lsp::CompletionEditItem>,
        prefix: &str,
        ime_composing: bool,
    ) -> Result<(), CompletionSuppressed> {
        let ver = self.fences.active_version();
        let res = intelligence::open_ranked_completion(
            &mut self.completion,
            ver,
            items,
            prefix,
            ime_composing,
        );
        if res.is_ok() {
            self.completion_requests_sent = self.completion_requests_sent.saturating_add(1);
        }
        res
    }

    /// Returns the cached Domain B LSP intelligence store (inlay hints, document symbols, outline).
    pub(crate) const fn intel(&self) -> &intelligence::LspIntelligenceCache {
        &self.intel
    }

    /// Mutably accesses the cached Domain B LSP intelligence store.
    #[cfg_attr(not(test), allow(dead_code, reason = "Populated by async LSP response polling"))]
    pub(crate) const fn intel_mut(&mut self) -> &mut intelligence::LspIntelligenceCache {
        &mut self.intel
    }

    /// Returns how many completion requests have been dispatched since creation.
    #[cfg(test)]
    pub(crate) const fn completion_requests_sent(&self) -> u64 {
        self.completion_requests_sent
    }

    /// Opens Signature Help (`Ctrl+P` / `(` / `,`) above the caret.
    pub(crate) fn open_signature_help(&mut self, signatures: Vec<String>, active_param: usize) {
        self.signature_help.open(signatures, active_param);
    }

    /// Records a forward jump (`Ctrl+B` / `Alt+F7`) into `NavHistory`.
    #[cfg_attr(not(test), allow(dead_code, reason = "Called by definition/references jump handlers"))]
    pub(crate) fn record_navigation_jump(&mut self, from: NavLocation, to: NavLocation) -> NavLocation {
        self.nav.record_and_jump(from, to)
    }

    /// Returns the active hover tooltip model, if visible.
    pub(crate) const fn active_hover(&self) -> Option<&ActiveHoverPopup> {
        self.active_hover.as_ref()
    }

    /// Exposes Signature Help popup state for emission above the caret.
    pub(crate) const fn signature_help(&self) -> &SignatureHelpState {
        &self.signature_help
    }

    /// Exposes Peek Definition / References state for inline `260px` card emission.
    pub(crate) const fn peek(&self) -> &PeekPopupState {
        &self.peek
    }

    /// Opens Peek Definition / References popup with resolved locations.
    pub(crate) fn open_peek(&mut self, title: String, locations: Vec<NavLocation>) {
        intelligence::LspIntelligenceCache::open_peek(&mut self.peek, title, locations);
    }

    /// Opens Rename preview modal with an in-memory plan (no disk writes until confirmed).
    pub(crate) fn open_rename_preview(
        &mut self,
        symbol: String,
        new_name: String,
        plan: crate::workbench_app::lsp::real_ops::PendingRenamePlan,
    ) {
        self.intel
            .open_rename_preview(&mut self.rename_preview, symbol, new_name, plan);
    }

    /// Exposes multi-file Rename preview state for `DiffPreviewDialog` emission.
    pub(crate) const fn rename_preview(&self) -> &RenamePreviewState {
        &self.rename_preview
    }

    /// Mutably accesses Peek popup state for keyboard/selection updates.
    pub(crate) const fn peek_mut(&mut self) -> &mut PeekPopupState {
        &mut self.peek
    }

    /// Mutably accesses Rename preview state for live editable target-name input.
    pub(crate) const fn rename_preview_mut(&mut self) -> &mut RenamePreviewState {
        &mut self.rename_preview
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
        self.signature_help.close();
        self.peek.open = false;
        self.rename_preview.open = false;
        let _ = self.intel.take_pending_rename();
        self.intel.close_extra_popups();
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
