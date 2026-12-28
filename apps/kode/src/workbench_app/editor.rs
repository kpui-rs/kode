// @author kongweiguang

//! Revision-aware editor composition shared by the workbench and acceptance harness.

mod analysis;
mod analysis_worker;
mod delta;
mod outline;

pub(crate) use self::delta::deltas_for_edits;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use kode_buffer::{BufferError, TextBuffer};
use kode_core::services::{
    DocumentEntry, DocumentId, InputDisposition, InputEvent, InputInterceptor, ViewId,
};
#[cfg(test)]
use kode_editor::EditorDocument;
#[cfg(test)]
use kode_editor::WrapMode;
use kode_editor::modal::{CursorShape, VimAction, VimInputInterceptor, VimStatus};
use kode_editor::{
    EditorDriver, EditorMsg, EditorProps, EditorState, FoldingMap, GrammarRegistry, GutterColumns,
    GutterLayoutConfig,
};
#[cfg(test)]
use kpui::kernel::MountCtx;
use kpui::kernel::{ComponentDriver, Tx};
#[cfg(test)]
use kpui::types::ScopeId;
use kpui::types::{ImeComposition, Px, Rect};

use self::outline::OutlineIndex;

/// Debounce before a full folding/outline rebuild after rapid edits settle.
pub(crate) const ANALYSIS_DEBOUNCE: Duration = Duration::from_millis(80);
/// Honest full-document analysis budget; larger snapshots skip analysis cleanly.
/// Debug probe: 1 MiB ~352 ms / 5.3 MiB retained, 5 MiB ~1.8 s / 23.4 MiB, 10 MiB ~3.6 s /
/// 46.8 MiB. A 2 MiB cap bounds the uninterruptible lex pass and retained heap while covering
/// normal source files; the UI reports no error for skipped oversized documents.
pub(crate) const MAX_ANALYSIS_SNAPSHOT_BYTES: u64 = 2 * 1024 * 1024;
/// Small files wait briefly on open so the first fold projection appears without a blank flash.
const SYNC_OPEN_ANALYSIS_BYTES: u64 = 64 * 1024;
const SYNC_OPEN_ANALYSIS_WAIT: Duration = Duration::from_millis(250);
static BUILTIN_GRAMMARS: OnceLock<Result<Arc<GrammarRegistry>, String>> = OnceLock::new();

/// Test-only counter proving the typing hot path never materializes full buffer text.
#[cfg(test)]
pub(crate) mod read_audit {
    use std::cell::Cell;

    thread_local! {
        static READ_TEXT_CALLS: Cell<usize> = const { Cell::new(0) };
    }

    /// Records one full-buffer materialization through the audited helper.
    pub(crate) fn record() {
        READ_TEXT_CALLS.with(|calls| calls.set(calls.get().saturating_add(1)));
    }

    /// Resets the counter before a measured operation.
    pub(crate) fn reset() {
        READ_TEXT_CALLS.with(|calls| calls.set(0));
    }

    /// Returns how many full-buffer materializations occurred since reset on this thread.
    pub(crate) fn count() -> usize {
        READ_TEXT_CALLS.with(Cell::get)
    }
}

/// Centralizes full-buffer reads so tests can audit that the edit path performs zero reads.
pub(crate) fn read_buffer_text(buffer: &TextBuffer) -> Result<String, BufferError> {
    #[cfg(test)]
    read_audit::record();
    buffer.read_text()
}

/// Publishes the immutable built-in grammar catalog once for all app workbench instances.
fn builtin_grammars() -> Result<Arc<GrammarRegistry>, String> {
    BUILTIN_GRAMMARS
        .get_or_init(|| {
            let registry = GrammarRegistry::new();
            registry
                .install_builtins()
                .map_err(|error| format!("built-in grammar installation failed: {error}"))?;
            Ok(Arc::new(registry))
        })
        .clone()
}

/// The registry-owned document projected by the editor composition.
pub(crate) type DocumentTab = DocumentEntry;

/// Captures one edit in both pre-mutation and post-mutation coordinates.
///
/// Old line/byte bounds are captured before the buffer changes so callers never infer old
/// positions from already-mutated line tables; `inserted_lines` and `new_total_lines` are
/// filled after mutation completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditDelta {
    pub(crate) old_start_line: u64,
    pub(crate) old_end_line: u64,
    pub(crate) inserted_lines: u64,
    pub(crate) new_total_lines: u64,
    pub(crate) old_start_byte: u64,
    pub(crate) old_end_byte: u64,
    pub(crate) new_end_byte: u64,
}

/// Cached folding and outline products for one stable `DocumentId`.
#[derive(Debug, Default)]
struct DocumentAnalysisState {
    folding: FoldingMap,
    symbols: Option<OutlineIndex>,
    revision: u64,
    source_generation: u64,
    line_count: u64,
    stale: bool,
}

/// Fold-collapse projection owned independently by one pane view.
#[derive(Debug)]
struct ViewFoldState {
    document_id: DocumentId,
    folding: FoldingMap,
}

/// Session-restored fold anchors waiting for the first analysis result of a document.
#[derive(Debug)]
struct PendingFoldRestore {
    view_id: Option<ViewId>,
    lines: Vec<u64>,
}

/// Owns grammar generations, mounted `EditorDriver` state, and optional Vim input interception.
#[derive(Debug)]
pub(crate) struct EditorComposition {
    driver_state: Option<EditorState>,
    grammars: Arc<GrammarRegistry>,
    worker: analysis_worker::AnalysisWorker,
    highlight_cache: std::cell::RefCell<crate::workbench_app::syntax::highlight::HighlightCache>,
    analyses: BTreeMap<DocumentId, DocumentAnalysisState>,
    view_folds: BTreeMap<ViewId, ViewFoldState>,
    active_view: Option<ViewId>,
    pending_folds: BTreeMap<DocumentId, PendingFoldRestore>,
    fallback_folding: FoldingMap,
    analysis_issue: Option<String>,
    props: Option<EditorProps>,
    viewport_width_px: f32,
    viewport_height_px: f32,
    line_height_px: f32,
    char_advance_px: f32,
    word_wrap: bool,
    vim: VimInputInterceptor,
    vim_enabled: bool,
}

impl EditorComposition {
    /// Reuses one validated built-in catalog because compiled grammars share a process budget.
    pub(crate) fn new() -> Result<Self, String> {
        let grammars = builtin_grammars()?;
        let worker = analysis_worker::AnalysisWorker::spawn(Arc::clone(&grammars));
        Ok(Self {
            driver_state: None,
            grammars,
            worker,
            highlight_cache: std::cell::RefCell::new(
                crate::workbench_app::syntax::highlight::HighlightCache::default(),
            ),
            analyses: BTreeMap::new(),
            view_folds: BTreeMap::new(),
            active_view: None,
            pending_folds: BTreeMap::new(),
            fallback_folding: FoldingMap::default(),
            analysis_issue: None,
            props: None,
            viewport_width_px: crate::theme::metrics::DEFAULT_WINDOW_W
                - crate::theme::metrics::LEFT_DOCK
                - crate::theme::metrics::STRIPE_W * 2.0,
            viewport_height_px: crate::theme::metrics::DEFAULT_WINDOW_H
                - crate::theme::metrics::TOP_BAR
                - crate::theme::metrics::STATUS_HEIGHT
                - crate::theme::metrics::TAB_HEIGHT,
            line_height_px: crate::theme::metrics::CODE_LINE_HEIGHT,
            char_advance_px: crate::workbench_app::font_metrics::mono_cell_width_px(
                crate::theme::metrics::CODE_FONT,
            ),
            word_wrap: false,
            vim: VimInputInterceptor::new(),
            vim_enabled: false,
        })
    }

    /// Updates live viewport and font metrics used when mounting or updating `EditorDriver`.
    #[allow(
        dead_code,
        reason = "Called by host viewport/font-size sync hooks to keep EditorDriver authoritative."
    )]
    pub(crate) fn sync_viewport_prefs(
        &mut self,
        viewport_width_px: f32,
        viewport_height_px: f32,
        font_size_px: u8,
        line_height_px: u8,
        word_wrap: bool,
    ) {
        self.viewport_width_px = viewport_width_px.max(crate::theme::metrics::EDITOR_MIN_W);
        self.viewport_height_px = viewport_height_px.max(96.0);
        self.line_height_px = f32::from(line_height_px.max(12));
        self.char_advance_px =
            crate::workbench_app::font_metrics::mono_cell_width_px(f32::from(font_size_px.max(8)));
        self.word_wrap = word_wrap;
    }

    /// Computes dynamic gutter geometry using the frozen blueprint column order.
    #[allow(
        dead_code,
        reason = "Shared gutter helper for layout and popup anchoring."
    )]
    pub(crate) fn gutter_columns(&self, total_lines: u64, show_blame: bool) -> GutterColumns {
        GutterColumns::compute(
            GutterLayoutConfig {
                show_blame,
                ..GutterLayoutConfig::default()
            },
            total_lines,
            self.char_advance_px,
        )
    }

    /// Forwards transient inline IME preedit into the test-mounted driver only.
    ///
    /// The live IME path clears its own composition state; this legacy bridge stays for
    /// headless `EditorDriver` tests and is removed together with the driver in F1.
    pub(crate) fn set_ime_preedit(&mut self, preedit: Option<ImeComposition>) {
        if let (Some(state), Some(props)) = (self.driver_state.as_mut(), self.props.as_ref()) {
            let _ = EditorDriver::update(
                state,
                props,
                EditorMsg::SetImePreedit(preedit),
                &mut Tx::begin_mutable(),
            );
        }
    }

    /// Returns the authoritative caret rectangle computed by the test-mounted `EditorDriver`.
    #[allow(
        dead_code,
        reason = "Test-only helper retained for popup anchor assertions until F1."
    )]
    pub(crate) fn caret_rect(&self) -> Option<Rect<Px>> {
        let (state, props) = (self.driver_state.as_ref()?, self.props.as_ref()?);
        Some(state.completion_anchor_rect(props))
    }

    /// Installs the host wake handle on the single workbench analysis worker.
    pub(crate) fn set_wake_handle(&mut self, wake: crate::fixture::host::AsyncWakeHandle) {
        self.worker.set_wake_handle(wake);
    }

    /// Mounts the legacy `EditorDriver` snapshot for headless tests only.
    #[cfg(test)]
    fn mount_test_driver(
        &mut self,
        display_path: &str,
        line_count: u64,
        text: &str,
    ) -> Result<(), String> {
        let document = EditorDocument::from_text(Arc::<str>::from(display_path), text)
            .map_err(|error| format!("editor document snapshot failed: {error:?}"))?;
        let gutter = self.gutter_columns(line_count, false);
        let wrap_mode = if self.word_wrap {
            WrapMode::SoftWrap {
                viewport_width_px: (self.viewport_width_px - gutter.total_width_px).max(120.0),
                column_width_px: self.char_advance_px,
            }
        } else {
            WrapMode::HardNoWrap
        };
        let props = EditorProps::new(document)
            .with_viewport(self.viewport_width_px, self.viewport_height_px)
            .with_metrics(
                self.line_height_px,
                self.char_advance_px,
                gutter.total_width_px,
            )
            .with_wrap_mode(wrap_mode);
        let mut mount = MountCtx::new(ScopeId::INVALID);
        self.driver_state = EditorDriver::mount(&props, &mut mount).ok();
        self.props = Some(props);
        Ok(())
    }

    /// Clears every cached projection after the final view closes.
    pub(crate) fn clear(&mut self) {
        self.worker.cancel_missing(&BTreeSet::new());
        self.worker.set_active_document(None);
        self.highlight_cache.borrow_mut().clear();
        self.analyses.clear();
        self.view_folds.clear();
        self.pending_folds.clear();
        self.active_view = None;
        self.props = None;
        self.driver_state = None;
        self.fallback_folding = FoldingMap::default();
    }

    /// Returns whether the active source currently has a bounded component-driver snapshot.
    pub(crate) const fn is_driver_ready(&self) -> bool {
        self.props.is_some()
    }

    /// Returns the bounded props snapshot consumed by headless component tests only.
    #[allow(
        dead_code,
        reason = "Headless acceptance tests inspect the mounted EditorDriver props snapshot."
    )]
    pub(crate) const fn props(&self) -> Option<&EditorProps> {
        self.props.as_ref()
    }

    /// Returns the active view's folding projection over its document's shared analysis.
    pub(crate) fn folding(&self) -> &FoldingMap {
        let Some(view_id) = self.active_view else {
            return &self.fallback_folding;
        };
        self.view_folds
            .get(&view_id)
            .map_or(&self.fallback_folding, |state| &state.folding)
    }

    /// Returns one specific view's folding projection (used by split-pane projection).
    pub(crate) fn folding_for_view(&self, view_id: ViewId) -> Option<&FoldingMap> {
        self.view_folds.get(&view_id).map(|state| &state.folding)
    }

    /// Allows host commands to preserve fold choices by logical source line.
    #[allow(
        dead_code,
        reason = "The interactive editor host binds fold commands to this state projection."
    )]
    pub(crate) fn folding_mut(&mut self) -> &mut FoldingMap {
        if let Some(view_id) = self.active_view
            && let Some(state) = self.view_folds.get_mut(&view_id)
        {
            return &mut state.folding;
        }
        &mut self.fallback_folding
    }

    /// Returns the active view's document outline when a bounded snapshot is available.
    pub(crate) fn symbols(&self) -> Option<&OutlineIndex> {
        let view_id = self.active_view?;
        let document_id = self.view_folds.get(&view_id)?.document_id;
        self.analyses.get(&document_id)?.symbols.as_ref()
    }

    /// Returns the published grammar generation used by LSP freshness stamps and inspection.
    pub(crate) fn grammar_generation(&self) -> u64 {
        self.grammars.generation()
    }

    /// Toggles the modal provider without changing host event delivery when it is disabled.
    pub(crate) fn set_vim_enabled(&mut self, enabled: bool) {
        self.vim_enabled = enabled;
    }

    /// Returns whether Vim interception is currently active.
    pub(crate) const fn vim_enabled(&self) -> bool {
        self.vim_enabled
    }

    /// Returns a read-only snapshot of the live Vim mode, cursor shape, and pending keys.
    pub(crate) fn vim_status(&self) -> VimStatus {
        self.vim.status()
    }

    /// Returns the uppercase statusbar mode pill label when Vim mode is enabled.
    pub(crate) fn vim_badge_label(&self) -> Option<&'static str> {
        self.vim_enabled.then(|| self.vim.status().pill_label())
    }

    /// Returns the active pending keyseq indicator (for example `d2w` or `ci`) when Vim is on.
    pub(crate) fn vim_pending_seq(&self) -> String {
        if self.vim_enabled {
            self.vim.status().pending().display_seq().to_owned()
        } else {
            String::new()
        }
    }

    /// Returns the inline Ex/search command buffer prefixed with `:`, `/`, or `?` when active.
    pub(crate) fn vim_ex_line(&self) -> Option<String> {
        if !self.vim_enabled {
            return None;
        }
        let status = self.vim.status();
        let prefix = status.command_prefix()?;
        Some(format!("{prefix}{}", status.pending().command_line()))
    }

    /// Returns the active caret shape requested by the live Vim state.
    #[allow(
        dead_code,
        reason = "Consumed by editor caret renderer for Block/Bar/Underline shape."
    )]
    pub(crate) fn vim_cursor_shape(&self) -> CursorShape {
        if self.vim_enabled {
            self.vim.status().cursor_shape()
        } else {
            CursorShape::Bar
        }
    }

    /// Drains the last completed semantic `VimAction` emitted by `intercept`.
    pub(crate) fn vim_take_action(&self) -> Option<VimAction> {
        self.vim.take_action()
    }

    /// Sends normalized input through the user-enabled modal provider before normal keymaps.
    pub(crate) fn intercept(&self, event: &InputEvent) -> InputDisposition {
        if self.vim_enabled {
            self.vim.intercept(event)
        } else {
            InputDisposition::Continue
        }
    }
}

#[cfg(test)]
mod analysis_worker_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Ensures the real editor grammar registry installs before the first source projection.
    #[test]
    fn editor_composition_installs_grammar_generation() {
        let composition = EditorComposition::new()
            .unwrap_or_else(|error| panic!("editor composition failed: {error}"));
        assert!(composition.grammar_generation() > 0);
        assert!(composition.props().is_none());
    }

    /// Confirms disabled Vim input continues through the normal host pipeline.
    #[test]
    fn vim_interception_is_opt_in() {
        let mut composition = EditorComposition::new()
            .unwrap_or_else(|error| panic!("editor composition failed: {error}"));
        let event = InputEvent {
            key: "i".to_owned(),
            modifiers: 0,
        };
        assert_eq!(composition.intercept(&event), InputDisposition::Continue);
        composition.set_vim_enabled(true);
        assert_ne!(composition.intercept(&event), InputDisposition::Continue);
    }
}
