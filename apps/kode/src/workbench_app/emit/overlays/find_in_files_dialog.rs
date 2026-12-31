// @author kongweiguang
#![deny(unsafe_code)]

//! Floating Find/Replace in Files dialog matching the compact 7-row layout:
//! 1. Header bar (title + inline count + File mask checkbox/input + funnel + pin)
//! 2. Full-width Find input (history dropdown + clear + Cc/W/.* toggles)
//! 3. Full-width Replace input (Replace mode only, with AA Preserve Case toggle)
//! 4. Scope tabs strip (In Project | Directory | Open Files | Scope + active scope pill)
//! 5. Dense single-line match list with amber match pills and right-aligned shortened paths
//! 6. Thin file context strip + multi-color syntax-highlighted code preview
//! 7. Footer bar (Open results in new tab + Ctrl+Enter hint + action buttons)

use kode_core::search::{BROWSE_DELAY_MS, SEARCH_DELAY_MS, SearchHit};
use kpui::prelude::{BoundAction, NodeKey, Route, SlotWriter};

use crate::search_panel::modal_state::ModalPreviewContext;
use crate::search_panel::view_state::SearchPanelViewState;
use crate::workbench_app::emit::common::{RenderContext, command_action, key as make_key};
use crate::workbench_app::messages::Command;

pub(crate) mod actions;
#[path = "find_in_files_dialog/footer.rs"]
mod footer;
#[path = "find_in_files_dialog/inputs.rs"]
mod inputs;
#[path = "find_in_files_dialog/popovers.rs"]
mod popovers;
#[path = "find_in_files_dialog/preview.rs"]
mod preview;
#[path = "find_in_files_dialog/results.rs"]
mod results;

use self::actions::FindModalAction;
use self::footer::emit_dialog_footer;
use self::inputs::{
    apply_fixed_h, emit_compact_header_bar, emit_query_bar, emit_replace_bar,
    emit_scope_tabs_strip,
};
use self::popovers::emit_header_popovers;
use self::preview::emit_preview_pane;
use self::results::emit_dialog_results;

#[cfg_attr(
    not(test),
    allow(unused_imports, reason = "Shared geometry token for Replace All modal")
)]
pub(crate) use crate::workbench_app::chrome::tokens::{
    FIND_DIALOG_DEFAULT_HEIGHT_PX, FIND_DIALOG_DEFAULT_WIDTH_PX, FIND_DIALOG_MIN_HEIGHT_PX,
    FIND_DIALOG_MIN_WIDTH_PX, FIND_DIALOG_RADIUS_PX,
    FIND_PREVIEW_SPLIT_RATIO as PREVIEW_SPLIT_RATIO,
    FIND_RESULTS_SPLIT_RATIO as RESULTS_SPLIT_RATIO, SCRIM_PAD_PX,
};
#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::FIND_REPLACE_CONFIRM_WIDTH_PX as REPLACE_CONFIRM_CARD_WIDTH_PX;

/// Virtual tab suffix identifying an opened Search Editor snapshot.
pub(crate) const SEARCH_EDITOR_TAB_SUFFIX: &str = ".kode-search";

/// Computed layout metrics for the floating `Find in Files` dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FindDialogGeometry {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) results_height: f32,
    pub(crate) preview_height: f32,
    pub(crate) radius: f32,
    pub(crate) search_delay_ms: u64,
    pub(crate) browse_delay_ms: u64,
}

impl FindDialogGeometry {
    /// Clamps requested dimensions into `[520x360, viewport*0.9]` and computes the 45%/55% split.
    #[must_use]
    pub(crate) fn compute(
        requested_w: f32,
        requested_h: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Self {
        let max_w = (viewport_w * 0.9).max(FIND_DIALOG_MIN_WIDTH_PX);
        let max_h = (viewport_h * 0.9).max(FIND_DIALOG_MIN_HEIGHT_PX);
        let width = requested_w.clamp(FIND_DIALOG_MIN_WIDTH_PX, max_w);
        let height = requested_h.clamp(FIND_DIALOG_MIN_HEIGHT_PX, max_h);
        let body_h = (height - 110.0).max(160.0);
        Self {
            width,
            height,
            results_height: body_h * RESULTS_SPLIT_RATIO,
            preview_height: body_h * PREVIEW_SPLIT_RATIO,
            radius: FIND_DIALOG_RADIUS_PX,
            search_delay_ms: SEARCH_DELAY_MS,
            browse_delay_ms: BROWSE_DELAY_MS,
        }
    }

    /// Returns the default `760x600` geometry clamped for the given viewport.
    #[must_use]
    pub(crate) fn default_for_viewport(viewport_w: f32, viewport_h: f32) -> Self {
        Self::compute(
            FIND_DIALOG_DEFAULT_WIDTH_PX,
            FIND_DIALOG_DEFAULT_HEIGHT_PX,
            viewport_w,
            viewport_h,
        )
    }
}

/// Action bundle bound into the floating Find/Replace in Files modal controls.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FindDialogActions {
    pub(crate) open_in_dock: Option<BoundAction>,
    pub(crate) open_in_editor_tab: Option<BoundAction>,
    pub(crate) replace_current: Option<BoundAction>,
    pub(crate) replace_all: Option<BoundAction>,
    pub(crate) focus_include: Option<BoundAction>,
    pub(crate) focus_replace: Option<BoundAction>,
    pub(crate) scope_actions: [Option<BoundAction>; 4],
    pub(crate) open_location_route: Option<Route<u64>>,
}

/// State descriptor driving the floating Find/Replace in Files dialog emitter.
#[derive(Clone, Debug)]
pub(crate) struct FindInFilesDialogState<'a> {
    pub(crate) open: bool,
    pub(crate) replace_mode: bool,
    pub(crate) query: &'a str,
    pub(crate) selected_index: usize,
    pub(crate) hits: &'a [SearchHit],
    pub(crate) view_state: &'a SearchPanelViewState,
    pub(crate) requested_size: (f32, f32),
    pub(crate) regex_error: Option<&'a str>,
    pub(crate) results_stale: bool,
    pub(crate) replace_enabled: bool,
    pub(crate) preview_context: Option<&'a ModalPreviewContext>,
}

/// Encodes one modal-local control action on the existing `search_dismiss_hit` route.
#[inline]
pub(super) fn modal_action(context: &RenderContext<'_>, action: FindModalAction) -> BoundAction {
    context.routes.search_dismiss_hit.bind(action.encode())
}

/// Emits the centered scrim + compact 7-row floating Find/Replace in Files overlay.
#[cold]
#[inline(never)]
pub(crate) fn emit_overlay_scrim(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.w6.find_in_files_open {
        return;
    }
    let geom = FindDialogGeometry::default_for_viewport(
        context.viewport.width.0,
        context.viewport.height.0,
    );
    let card_w = geom
        .width
        .min(800.0)
        .min((context.viewport.width.0 - SCRIM_PAD_PX * 2.0).max(320.0));
    let card_h = geom
        .height
        .min(560.0)
        .min((context.viewport.height.0 - SCRIM_PAD_PX * 2.0).max(240.0));
    let x = ((context.viewport.width.0 - card_w) * 0.5 - SCRIM_PAD_PX).max(0.0);
    let y = ((context.viewport.height.0 - card_h) * 0.5 - SCRIM_PAD_PX).max(0.0);
    let scrim_dismiss = modal_action(context, FindModalAction::ScrimDismiss);
    let noop = command_action(context, Command::Noop);
    let scrim = make_key("kode/overlay/find_in_files/scrim");
    let frame = make_key("kode/overlay/find_in_files/frame");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(scrim_dismiss);
    writer.begin_container(frame, context.styles.shell.controls.settings_card);
    writer.on_click(noop);
    let _ = kpui::kit::Anchored::apply_box(writer, x, y, card_w, card_h);

    let (projected_hits, clamped_sel, replace_current) = collect_visible_modal_hits(context);
    let modal = &context.shell.w6.search_view.modal;
    let dialog_state = FindInFilesDialogState {
        open: true,
        replace_mode: context.shell.w6.find_in_files_replace,
        query: context.shell.search_query.as_str(),
        selected_index: clamped_sel,
        hits: &projected_hits,
        view_state: &context.shell.w6.search_view,
        requested_size: (card_w, card_h),
        regex_error: modal.regex_error.as_deref(),
        results_stale: modal.results_stale,
        replace_enabled: modal.replace_enabled,
        preview_context: if modal.regex_error.is_some() {
            None
        } else {
            modal.preview_context.as_ref()
        },
    };
    let actions = FindDialogActions {
        open_in_dock: Some(command_action(context, Command::FocusSearch)),
        open_in_editor_tab: Some(command_action(context, Command::SearchOpenInEditorTab)),
        replace_current,
        replace_all: Some(command_action(context, Command::SearchReplaceAll)),
        focus_include: Some(command_action(context, Command::SearchFocusInclude)),
        focus_replace: Some(command_action(context, Command::SearchFocusReplace)),
        scope_actions: [
            Some(command_action(context, Command::SearchSetScope(0))),
            Some(command_action(context, Command::SearchSetScope(1))),
            Some(command_action(context, Command::SearchSetScope(2))),
            Some(command_action(context, Command::SearchSetScope(3))),
        ],
        open_location_route: Some(context.routes.open_location),
    };
    emit(writer, context, &dialog_state, actions);
    writer.end();
    writer.end();
}

/// Filters dismissed hits via the shared `is_hit_dismissed` predicate, clamps selection, and binds Replace.
fn collect_visible_modal_hits(
    context: &RenderContext<'_>,
) -> (Vec<SearchHit>, usize, Option<BoundAction>) {
    let view_state = &context.shell.w6.search_view;
    if view_state.modal.regex_error.is_some() {
        return (Vec::new(), 0, None);
    }
    let projected_hits: Vec<SearchHit> = context
        .view
        .search
        .hits
        .iter()
        .filter(|h| !view_state.is_hit_dismissed(&h.path, h.line, h.column))
        .map(|h| SearchHit {
            path: h.path.clone(),
            line: h.line,
            column: h.column,
            matched_text: h.matched_text.clone(),
            snippet: std::sync::Arc::clone(&h.snippet),
            snippet_match_bytes: h.snippet_match_bytes.clone(),
        })
        .collect();
    let clamped_sel = if projected_hits.is_empty() {
        0
    } else {
        context
            .shell
            .w6
            .search_view
            .modal
            .selected_index
            .min(projected_hits.len() - 1)
    };
    let replace_current = projected_hits.get(clamped_sel).map(|hit| {
        let loc_id = context.intern_location(&hit.path, hit.line, hit.column);
        context.routes.search_replace_current.bind(loc_id)
    });
    (projected_hits, clamped_sel, replace_current)
}

/// Emits the compact 7-row Find/Replace in Files dialog using strictly in-memory snippets.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
) {
    if !state.open {
        return;
    }
    let geom = FindDialogGeometry::compute(
        state.requested_size.0,
        state.requested_size.1,
        context.viewport.width.0,
        context.viewport.height.0,
    );
    let has_scope_hint = crate::workbench_app::emit::project::search::scope::empty_active_scope_hint(
        state.view_state.modal.scope,
        Some(context.view.active_path.as_str()),
    )
    .is_some();
    // Row 1 (36) + Row 2 (34) + Row 4 (30) + 3 dividers (3) + Row 7 (40) = 143px base overhead.
    let overhead = 143.0
        + if state.replace_mode { 34.0 } else { 0.0 }
        + if state.regex_error.is_some() { 20.0 } else { 0.0 }
        + if has_scope_hint { 20.0 } else { 0.0 };
    let body_h = (geom.height - overhead).max(160.0);
    let results_h = (body_h * RESULTS_SPLIT_RATIO).floor();
    let preview_h = (body_h - results_h).max(72.0);
    let node: NodeKey = make_key("kode/overlay/find_in_files");
    writer.begin_container(node, context.styles.shell.dock.body);
    // Row 1: Compact header bar.
    emit_compact_header_bar(writer, context, node, state, actions.focus_include);
    // Row 2: Full-width Find input bar (plus optional inline regex error hint).
    emit_query_bar(writer, context, node, state);
    // Row 3: Full-width Replace input bar (immediately below Find in Replace mode).
    if state.replace_mode {
        emit_replace_bar(writer, context, node, state, actions.focus_replace);
    }
    // Row 4: Compact scope tabs strip + right-side scope pill.
    emit_scope_tabs_strip(writer, context, node, state, actions.scope_actions);
    emit_dialog_divider(writer, context, node.child(18));
    // Row 5: Dense single-line match list.
    emit_dialog_results(writer, context, node, state, actions, results_h, geom.width);
    emit_dialog_divider(writer, context, node.child(19));
    // Row 6: Thin file context strip + live syntax-highlighted code preview.
    emit_preview_pane(
        writer,
        context,
        node,
        state.hits.get(state.selected_index),
        state.preview_context,
        preview_h,
        state.regex_error.is_some(),
    );
    emit_dialog_divider(writer, context, node.child(29));
    // Row 7: Bottom footer bar.
    emit_dialog_footer(writer, context, node, state, actions);
    // Floating header popovers paint above Rows 2-4 without shifting vertical layout.
    emit_header_popovers(writer, context, node, state, geom.width);
    writer.end();
}

/// Emits a crisp 1px horizontal divider spanning the full dialog width.
fn emit_dialog_divider(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.splitters.horizontal_line);
    apply_fixed_h(writer, 1.0);
    writer.end();
}

/// Reports whether the modal should display `(updating...)` and dim prior hits.
///
/// Only treats `view_state.refreshing` as active while the search controller is still
/// `Searching`, preventing settled results from remaining dimmed or stuck updating.
pub(super) fn is_results_updating(
    search_state: crate::search_panel::SearchPanelState,
    state: &FindInFilesDialogState<'_>,
) -> bool {
    if state.regex_error.is_some() {
        return false;
    }
    state.results_stale
        || (state.view_state.refreshing
            && search_state == crate::search_panel::SearchPanelState::Searching)
}

/// Formats the header match/file summary (`2 matches in 1 file` / `No matches`).
pub(super) fn format_header_match_summary(
    state: &FindInFilesDialogState<'_>,
    search_state: crate::search_panel::SearchPanelState,
) -> String {
    if state.regex_error.is_some() {
        return String::new();
    }
    if state.hits.is_empty() {
        return crate::workbench_app::i18n::tr("search-summary-no-matches");
    }
    let mut unique_files = std::collections::BTreeSet::new();
    for hit in state.hits {
        unique_files.insert(hit.path.as_str());
    }
    let key = if is_results_updating(search_state, state) {
        "search-summary-matches-files-updating"
    } else {
        "search-summary-matches-files"
    };
    crate::workbench_app::i18n::tr_args(
        key,
        &[
            ("matches", kode_core::i18n::ArgValue::Int(state.hits.len() as i64)),
            ("files", kode_core::i18n::ArgValue::Int(unique_files.len() as i64)),
        ],
    )
}

/// Builds a virtual `.kode-search` tab title and formatted text snapshot for `Open in Editor`.
#[must_use]
pub(crate) fn build_search_editor_snapshot(query: &str, hits: &[SearchHit]) -> (String, String) {
    let label = if query.trim().is_empty() {
        format!("results{SEARCH_EDITOR_TAB_SUFFIX}")
    } else {
        let slug: String = query
            .chars()
            .take(24)
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect();
        format!("{slug}{SEARCH_EDITOR_TAB_SUFFIX}")
    };
    let mut out = String::new();
    let header = crate::workbench_app::i18n::tr_args(
        "search-editor-header",
        &[
            ("query", kode_core::i18n::ArgValue::Str(query)),
            ("count", kode_core::i18n::ArgValue::Int(hits.len() as i64)),
        ],
    );
    out.push_str(&format!("{header}\n\n"));
    for hit in hits {
        let snippet = if hit.snippet.is_empty() {
            hit.matched_text.as_str()
        } else {
            hit.snippet.as_ref()
        };
        out.push_str(&format!(
            "{}:{}:{}  {snippet}\n",
            hit.path, hit.line, hit.column
        ));
    }
    (label, out)
}

#[cfg(test)]
#[path = "find_in_files_dialog/contrast_tests.rs"]
mod contrast_tests;
