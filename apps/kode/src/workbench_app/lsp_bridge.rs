// @author kongweiguang
#![deny(unsafe_code)]

//! Thin workbench coordinator bridging Wave 9/DD-10 `kode_lsp` intelligence into `kode`.

mod async_slots;
pub(crate) mod completion_edit;
#[cfg(test)]
mod e6_tests;
pub(crate) mod intelligence;
pub(crate) mod navigation_feedback;
pub(crate) mod types;

use std::time::Duration;

use kode_lsp::{
    CompletionEditMode, CompletionPopupState, CompletionSuppressed, CompletionTransaction,
    HoverDwellTracker, LspPillInput, LspStatusPill, NavHistory, NavLocation, RequestFenceTracker,
};

pub(crate) use self::types::{
    ActiveHoverPopup, CompletionRuntimeState, HoverAnchor, LspRuntimeStatus, PeekPopupState,
    PointerHover, RenamePreviewState, SignatureHelpState,
};

/// Expands basic LSP snippet placeholders (`$1`, `${1:default}`) returning `(text, first_tabstop_range)`.
///
/// Delegates to `kode_lsp::expand_snippet` so nested braces, choices, and escapes are handled
/// consistently across the entire workbench without leaving raw `$1` markers in buffers.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Called by snippet completion commit handler")
)]
#[must_use]
pub(crate) fn expand_snippet_placeholders(template: &str) -> (String, Option<(usize, usize)>) {
    let (expanded, caret, stops) = kode_lsp::expand_snippet(template);
    let range = stops
        .first()
        .map(|s| (s.start, s.end))
        .or(Some((caret, caret)));
    (expanded, range)
}

/// Self-contained Wave 9/DD-10 LSP UI state embedded in `WorkbenchState`.
#[derive(Clone, Debug)]
pub(crate) struct LspBridge {
    fences: RequestFenceTracker,
    dwell: HoverDwellTracker,
    nav: NavHistory,
    completion: CompletionPopupState,
    completion_rt: CompletionRuntimeState,
    signature_help: SignatureHelpState,
    peek: PeekPopupState,
    rename_preview: RenamePreviewState,
    active_hover: Option<ActiveHoverPopup>,
    pointer_hover: Option<PointerHover>,
    dwell_hover: Option<PointerHover>,
    last_nav_origin: Option<NavLocation>,
    last_nav_destination: Option<NavLocation>,
    feedback: navigation_feedback::NavigationFeedback,
    pointer_hover_gen: u64,
    active_view_id: Option<u64>,
    active_server_name: Option<String>,
    server_running: bool,
    indexing: bool,
    last_fault: Option<String>,
    completion_requests_sent: u64,
    intel: intelligence::LspIntelligenceCache,
    interactions: async_slots::InteractionSlots,
    auxiliary: async_slots::AuxSlots,
}

impl LspBridge {
    /// Creates the UI state for language service requests and status.
    pub(crate) fn new() -> Self {
        Self {
            fences: RequestFenceTracker::new(),
            dwell: HoverDwellTracker::new(Duration::from_millis(300)),
            nav: NavHistory::default(),
            completion: CompletionPopupState::new(),
            completion_rt: CompletionRuntimeState::default(),
            signature_help: SignatureHelpState::default(),
            peek: PeekPopupState::default(),
            rename_preview: RenamePreviewState::default(),
            active_hover: None,
            pointer_hover: None,
            dwell_hover: None,
            last_nav_origin: None,
            last_nav_destination: None,
            feedback: navigation_feedback::NavigationFeedback::default(),
            pointer_hover_gen: 0,
            active_view_id: None,
            active_server_name: None,
            server_running: false,
            indexing: false,
            last_fault: None,
            completion_requests_sent: 0,
            intel: intelligence::LspIntelligenceCache::default(),
            interactions: async_slots::interaction_slots(),
            auxiliary: async_slots::auxiliary_slots(),
        }
    }

    /// Updates runtime status flags surfaced by the clickable statusbar LSP pill.
    pub(crate) fn set_runtime_status(&mut self, status: LspRuntimeStatus) {
        let was_running = self.server_running;
        match status {
            LspRuntimeStatus::Idle => {
                self.server_running = false;
                self.indexing = false;
                self.last_fault = None;
            }
            LspRuntimeStatus::Running(name) => {
                self.active_server_name = Some(name);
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
        if was_running && !self.server_running {
            self.cancel_all_async();
            self.clear_pointer_hover();
        }
    }

    /// Records a workspace switch, advancing `workspace_gen` and clearing stale popups/history.
    pub(crate) fn on_workspace_switched(&mut self) {
        self.cancel_all_async();
        let _ = self.fences.bump_workspace();
        self.nav.clear();
        self.last_nav_origin = None;
        self.last_nav_destination = None;
        self.clear_scroll_marks();
        self.active_server_name = None;
        self.server_running = false;
        self.indexing = false;
        self.last_fault = None;
        self.intel.clear_document();
        self.close_popups();
    }

    /// Synchronizes active tab URI and version for 5-tuple staleness fencing.
    pub(crate) fn on_document_changed(
        &mut self,
        uri: impl Into<String>,
        version: u64,
        view_id: u64,
    ) {
        let uri = uri.into();
        if self.fences.active_uri() != uri
            || self.fences.active_version() != version
            || self.active_view_id != Some(view_id)
        {
            self.clear_pointer_hover();
            self.cancel_navigation_request();
            self.cancel_navigation_feedback();
        }
        self.active_view_id = Some(view_id);
        self.fences.set_active_document(uri, version);
    }

    /// Dispatches a `Ctrl+Space` completion request and opens the popup menu.
    pub(crate) fn request_completion(&mut self, items: Vec<kode_lsp::CompletionEditItem>) {
        self.completion_requests_sent = self.completion_requests_sent.saturating_add(1);
        let ver = self.fences.active_version();
        let _ = self.completion.open(ver, items, false);
        self.completion_rt.scroll_offset = 0;
    }

    /// Fuzzy-ranks and opens completions while strictly suppressing UI during IME composition.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Used by fuzzy LSP completion trigger path")
    )]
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
            self.completion_rt.scroll_offset = 0;
            self.completion_rt.resolved_docs.clear();
            self.completion_rt.pending_resolve_index = None;
        }
        res
    }

    /// Returns the cached Domain B LSP intelligence store (inlay hints, document symbols, outline).
    pub(crate) const fn intel(&self) -> &intelligence::LspIntelligenceCache {
        &self.intel
    }

    /// Mutably accesses the cached Domain B LSP intelligence store.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Populated by async LSP response polling")
    )]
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

    /// Opens Signature Help preserving rich overload and parameter documentation.
    pub(crate) fn open_signature_help_result(&mut self, result: kode_lsp::SignatureHelpResult) {
        self.signature_help.open_with_result(result);
    }

    /// Mutably accesses Signature Help state (overload cycling, debounce, trigger checks).
    pub(crate) const fn signature_help_mut(&mut self) -> &mut SignatureHelpState {
        &mut self.signature_help
    }

    /// Records a forward jump (`F12` / `Alt+F7`) into `NavHistory`.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Called by definition/references jump handlers")
    )]
    pub(crate) fn record_navigation_jump(
        &mut self,
        from: NavLocation,
        to: NavLocation,
    ) -> NavLocation {
        if from == to {
            return to;
        }
        let same_file_move =
            from.path.eq_ignore_ascii_case(&to.path) && from.line.abs_diff(to.line) <= 2;
        let adjacent = self.last_nav_destination.as_ref().is_some_and(|dest| {
            dest.path.eq_ignore_ascii_case(&from.path) && dest.line.abs_diff(from.line) <= 2
        });
        let coalesced = self
            .last_nav_origin
            .as_ref()
            .filter(|last| {
                same_file_move
                    && adjacent
                    && last.path.eq_ignore_ascii_case(&from.path)
                    && last.line.abs_diff(from.line) <= 2
            })
            .cloned();
        let origin = coalesced.unwrap_or_else(|| from.clone());
        let destination = self.nav.record_and_jump(origin.clone(), to.clone());
        self.last_nav_origin = Some(origin);
        self.last_nav_destination = Some(to);
        destination
    }

    /// Returns the active hover tooltip model, if visible.
    pub(crate) fn active_hover(&self) -> Option<&ActiveHoverPopup> {
        self.active_hover
            .as_ref()
            .or_else(|| self.feedback.overlay())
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

    /// Opens a multi-target picker with the original jump position preserved until selection.
    pub(crate) fn open_navigation_picker(
        &mut self,
        title: String,
        locations: Vec<NavLocation>,
        previews: Vec<String>,
        origin: NavLocation,
        anchor: Option<(i32, i32)>,
    ) {
        self.open_peek(title, locations);
        self.peek.previews = previews;
        self.peek.origin = Some(origin);
        self.peek.anchor = anchor;
    }

    /// Opens Rename preview modal with an in-memory plan (no disk writes until confirmed).
    #[cfg(test)]
    pub(crate) fn open_rename_preview(
        &mut self,
        symbol: String,
        new_name: String,
        plan: crate::workbench_app::lsp::real_ops::PendingRenamePlan,
    ) {
        self.intel
            .open_rename_preview(&mut self.rename_preview, symbol, new_name, plan);
    }

    /// Opens Rename preview modal prefilled with the selected original symbol for instant replace.
    pub(crate) fn open_rename_preview_for_edit(
        &mut self,
        symbol: String,
        query_name: String,
        plan: crate::workbench_app::lsp::real_ops::PendingRenamePlan,
    ) {
        let initial_input = symbol.clone();
        self.intel.open_rename_preview_selected(
            &mut self.rename_preview,
            symbol,
            initial_input,
            query_name,
            plan,
        );
    }

    /// Computes a lightweight hash covering every transient LSP overlay field that affects paint.
    #[must_use]
    pub(crate) fn overlay_impact_hash(&self) -> u64 {
        let mut h = 0_u64;
        h ^= u64::from(self.active_hover().is_some()) << 48;
        h ^= self.active_hover_revision().rotate_left(23);
        h ^= (self.hover_scroll_offset() as u64).rotate_left(13);
        h ^= u64::from(self.completion().is_open()) << 49;
        h ^= u64::from(self.signature_help().open) << 50;
        h ^= u64::from(self.peek().open) << 51;
        h ^= u64::from(self.rename_preview().open) << 52;
        h ^= u64::from(self.intel().code_actions.open) << 53;
        h ^= u64::from(self.intel().workspace_symbols.open) << 54;
        if self.intel().code_actions.open {
            let ca = &self.intel().code_actions;
            h = h.rotate_left(7) ^ (ca.items.len() as u64);
            h = h.rotate_left(5) ^ (ca.selected as u64);
            for item in &ca.items {
                for &b in item.title.as_bytes() {
                    h = h.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b);
                }
            }
        }
        if self.peek().open {
            h = h.rotate_left(7) ^ (self.peek().locations.len() as u64);
            h = h.rotate_left(5) ^ (self.peek().selected as u64);
            for &b in self.peek().title.as_bytes() {
                h = h.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b);
            }
        }
        if self.rename_preview().open {
            let rp = self.rename_preview();
            h = h.rotate_left(7) ^ (rp.cursor as u64);
            h = h.rotate_left(3) ^ u64::from(rp.select_all);
            h = h.rotate_left(5) ^ (rp.files.len() as u64);
            for &b in rp.new_name.as_bytes() {
                h = h.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b);
            }
            for &b in rp.symbol.as_bytes() {
                h = h.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b);
            }
        }
        h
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
        let res = self
            .completion
            .accept_selected(source, actual_version, ime_composing, mode)
            .map(|tx| completion_edit::merge_transaction_edits(source, tx));
        if res.is_ok() {
            self.close_completion_with_origin();
        }
        res
    }

    /// Exposes the completion popup state for overlay rendering and arrow/filter actions.
    pub(crate) const fn completion(&self) -> &CompletionPopupState {
        &self.completion
    }

    /// Updates completion selection before accepting a clicked row index.
    pub(crate) fn select_completion_row(&mut self, index: usize) {
        self.completion.select_index(index);
        self.sync_completion_scroll();
    }

    /// Saves navigation state so a failed back or forward open can be rolled back.
    pub(crate) fn navigation_checkpoint(&self) -> NavHistory {
        self.nav.clone()
    }

    /// Restores navigation history after an unsuccessful file open.
    pub(crate) fn restore_navigation_checkpoint(&mut self, history: NavHistory) {
        self.nav = history;
    }

    /// Handles `Ctrl+Alt+Left` / `Alt+Left` back navigation.
    pub(crate) fn navigate_back(&mut self, current: NavLocation) -> Option<NavLocation> {
        self.last_nav_origin = None;
        self.last_nav_destination = None;
        self.nav.navigate_back(current)
    }

    /// Handles `Ctrl+Alt+Right` / `Alt+Right` forward navigation.
    pub(crate) fn navigate_forward(&mut self, current: NavLocation) -> Option<NavLocation> {
        self.last_nav_origin = None;
        self.last_nav_destination = None;
        self.nav.navigate_forward(current)
    }

    /// Dismisses transient hover and completion popups (for example on `Esc` or tab switch).
    pub(crate) fn close_popups(&mut self) {
        self.clear_pointer_hover();
        self.cancel_navigation_request();
        self.cancel_navigation_feedback();
        self.close_completion_with_origin();
        self.signature_help.close();
        self.peek.open = false;
        self.rename_preview.open = false;
        let _ = self.intel.take_pending_rename();
        self.intel.close_extra_popups();
    }

    /// Builds the clickable statusbar pill summary for the current LSP runtime state.
    pub(crate) fn status_pill(&self, errors: usize, warnings: usize) -> LspStatusPill {
        LspStatusPill::from_input(LspPillInput {
            running: self.server_running,
            indexing: self.indexing,
            fault: self.last_fault.as_deref(),
            server_name: self.active_server_name.as_deref(),
            errors,
            warnings,
        })
    }
}
