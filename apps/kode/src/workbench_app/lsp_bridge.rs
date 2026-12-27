// @author kongweiguang
#![deny(unsafe_code)]

//! Thin workbench coordinator bridging Wave 9 `kode_lsp` intelligence into `kode`.

pub(crate) mod intelligence;
mod async_slots;

use std::time::Instant;

use kode_lsp::{
    CompletionEditMode, CompletionPopupState, CompletionSuppressed, CompletionTransaction,
    HoverCardModel, HoverDwellTracker, HoverDwellTrigger, LspPillInput, LspStatusPill,
    NavHistory, NavLocation, RequestFenceTracker,
};

/// Runtime status transition published into the clickable statusbar LSP pill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LspRuntimeStatus {
    Idle,
    Running(String),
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

/// Symbol span and anchor captured from the current pointer hit test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PointerHover {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) anchor_x: i32,
    pub(crate) anchor_y: i32,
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
    pub(crate) origin: Option<NavLocation>,
    pub(crate) anchor: Option<(i32, i32)>,
    pub(crate) previews: Vec<String>,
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
    fences: RequestFenceTracker,
    dwell: HoverDwellTracker,
    nav: NavHistory,
    completion: CompletionPopupState,
    signature_help: SignatureHelpState,
    peek: PeekPopupState,
    rename_preview: RenamePreviewState,
    active_hover: Option<ActiveHoverPopup>,
    pointer_hover: Option<PointerHover>,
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
            dwell: HoverDwellTracker::default(),
            nav: NavHistory::default(),
            completion: CompletionPopupState::new(),
            signature_help: SignatureHelpState::default(),
            peek: PeekPopupState::default(),
            rename_preview: RenamePreviewState::default(),
            active_hover: None,
            pointer_hover: None,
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
        self.active_server_name = None;
        self.server_running = false;
        self.indexing = false;
        self.last_fault = None;
        self.intel.clear_document();
        self.close_popups();
    }

    /// Synchronizes active tab URI and version for 5-tuple staleness fencing.
    pub(crate) fn on_document_changed(&mut self, uri: impl Into<String>, version: u64, view_id: u64) {
        let uri = uri.into();
        if self.fences.active_uri() != uri || self.fences.active_version() != version || self.active_view_id != Some(view_id) {
            self.clear_pointer_hover();
        }
        self.active_view_id = Some(view_id);
        self.fences.set_active_document(uri, version);
    }

    /// Returns the generation associated with the current pointer hover slot.
    pub(crate) const fn pointer_hover_gen(&self) -> u64 {
        self.pointer_hover_gen
    }

    /// Returns the hovered symbol range used for paint and result validation.
    pub(crate) const fn pointer_hover(&self) -> Option<&PointerHover> {
        self.pointer_hover.as_ref()
    }

    /// Replaces the hovered symbol and invalidates any older pointer response.
    pub(crate) fn set_pointer_hover(&mut self, hover: PointerHover) -> bool {
        if self.pointer_hover.as_ref().is_some_and(|old| old.start == hover.start && old.end == hover.end) {
            return false;
        }
        self.clear_pointer_hover();
        self.pointer_hover = Some(hover);
        true
    }

    /// Removes the pointer link and tooltip immediately, advancing its generation.
    pub(crate) fn clear_pointer_hover(&mut self) -> bool {
        self.cancel_hover_request();
        let had_pointer = self.pointer_hover.take().is_some();
        let had_card = self.active_hover.take().is_some();
        let changed = had_pointer || had_card;
        self.pointer_hover_gen = self.pointer_hover_gen.saturating_add(1);
        let _ = self.dwell.cancel();
        changed
    }

    /// Publishes real documentation only while its pointer generation remains current.
    pub(crate) fn apply_pointer_hover(&mut self, generation: u64, summary: &str) -> bool {
        let Some(hover) = self.pointer_hover.as_ref().filter(|_| generation == self.pointer_hover_gen) else {
            return false;
        };
        self.active_hover = Some(ActiveHoverPopup {
            card: HoverCardModel { blocks: intelligence::parse_hover_markdown_blocks(summary), range: None },
            anchor_x: hover.anchor_x,
            anchor_y: hover.anchor_y,
            generation,
        });
        true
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

    /// Returns a due hover probe; callers must supply real server content before displaying a card.
    pub(crate) fn poll_hover_due(&mut self, now: Instant) -> Option<HoverDwellTrigger> {
        self.dwell.poll_due(now)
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

    /// Dispatches a `Ctrl+Space` completion request and opens the popup menu.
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

    /// Opens a multi-target picker with the original jump position preserved until selection.
    pub(crate) fn open_navigation_picker(&mut self, title: String, locations: Vec<NavLocation>, previews: Vec<String>, origin: NavLocation, anchor: Option<(i32, i32)>) {
        self.open_peek(title, locations);
        self.peek.previews = previews;
        self.peek.origin = Some(origin);
        self.peek.anchor = anchor;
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

    /// Saves navigation state so a failed back or forward open can be rolled back.
    pub(crate) fn navigation_checkpoint(&self) -> NavHistory {
        self.nav.clone()
    }

    /// Restores navigation history after an unsuccessful file open.
    pub(crate) fn restore_navigation_checkpoint(&mut self, history: NavHistory) {
        self.nav = history;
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
        self.clear_pointer_hover();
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
            running: self.server_running,
            indexing: self.indexing,
            fault: self.last_fault.as_deref(),
            server_name: self.active_server_name.as_deref(),
            errors,
            warnings,
        })
    }
}
