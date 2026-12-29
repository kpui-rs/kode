// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style floating `Find in Files` dialog geometry, `.kode-search` virtual tab builder,
//! live capture-group replace preview, and zero-I/O syntax-highlighted preview emitter.

use crate::icons::KodeIcon;
use kode_core::search::{BROWSE_DELAY_MS, SEARCH_DELAY_MS, SearchHit};
use kpui::prelude::{BoundAction, NodeKey, Route, SlotWriter};

use crate::search_panel::modal_state::ModalPreviewContext;
use crate::search_panel::replace::preview::{
    ReplacePreviewOptions, build_modal_row_replace_preview,
};
use crate::search_panel::view_state::{SEARCH_DIM_OPACITY, SearchPanelViewState};
use crate::workbench_app::emit::common::{
    RenderContext, command_action, icon_button, key as make_key, spacer, text_button,
};
use crate::workbench_app::messages::Command;

#[path = "find_in_files_dialog/grouped.rs"]
mod grouped;
#[path = "find_in_files_dialog/inputs.rs"]
mod inputs;
#[path = "find_in_files_dialog/preview.rs"]
mod preview;

use self::inputs::{apply_fixed_h, emit_filter_and_replace_bars, emit_query_bar, emit_scope_pills};
use self::preview::emit_preview_pane;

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

/// Action bundle bound into the floating `Find in Files` modal header, inputs, rows, and footer.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FindDialogActions {
    pub(crate) dismiss: Option<BoundAction>,
    pub(crate) open_in_dock: Option<BoundAction>,
    pub(crate) open_in_editor_tab: Option<BoundAction>,
    pub(crate) replace_all: Option<BoundAction>,
    pub(crate) focus_include: Option<BoundAction>,
    pub(crate) focus_exclude: Option<BoundAction>,
    pub(crate) focus_replace: Option<BoundAction>,
    pub(crate) scope_actions: [Option<BoundAction>; 4],
    pub(crate) open_location_route: Option<Route<u64>>,
}

/// State descriptor driving the floating `Find in Files` dialog emitter.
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

/// Emits the full centered scrim + IDEA-style floating `Find in Files` overlay.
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
    let card_w = geom.width.min(800.0).min((context.viewport.width.0 - SCRIM_PAD_PX * 2.0).max(320.0));
    let card_h = geom.height.min(560.0).min((context.viewport.height.0 - SCRIM_PAD_PX * 2.0).max(240.0));
    let x = ((context.viewport.width.0 - card_w) * 0.5 - SCRIM_PAD_PX).max(0.0);
    let y = ((context.viewport.height.0 - card_h) * 0.5 - SCRIM_PAD_PX).max(0.0);
    let dismiss = command_action(context, Command::CloseOverlays);
    let noop = command_action(context, Command::Noop);
    let scrim = make_key("kode/overlay/find_in_files/scrim");
    let frame = make_key("kode/overlay/find_in_files/frame");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(dismiss);
    writer.begin_container(frame, context.styles.shell.controls.settings_card);
    writer.on_click(noop);
    let _ = kpui::kit::Anchored::apply_box(writer, x, y, card_w, card_h);

    let projected_hits: Vec<SearchHit> = context
        .view
        .search
        .hits
        .iter()
        .map(|h| SearchHit {
            path: h.path.clone(),
            line: h.line,
            column: h.column,
            matched_text: h.matched_text.clone(),
            snippet: std::sync::Arc::clone(&h.snippet),
            snippet_match_bytes: h.snippet_match_bytes.clone(),
        })
        .collect();
    let modal = &context.shell.w6.search_view.modal;
    let clamped_sel = if projected_hits.is_empty() {
        0
    } else {
        modal.selected_index.min(projected_hits.len() - 1)
    };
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
        preview_context: modal.preview_context.as_ref(),
    };
    let actions = FindDialogActions {
        dismiss: Some(dismiss),
        open_in_dock: Some(command_action(context, Command::FocusSearch)),
        open_in_editor_tab: Some(command_action(context, Command::SearchOpenInEditorTab)),
        replace_all: Some(command_action(context, Command::SearchReplaceAll)),
        focus_include: Some(command_action(context, Command::SearchFocusInclude)),
        focus_exclude: Some(command_action(context, Command::SearchFocusExclude)),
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

/// Emits the IDEA-style floating `Find in Files` dialog using strictly in-memory precomputed snippets.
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
    let show_filters = state.view_state.modal.show_filters
        || !state.view_state.filters.include_spec.is_empty()
        || !state.view_state.filters.exclude_spec.is_empty();
    let overhead = 122.0
        + if show_filters { 32.0 } else { 0.0 }
        + if state.replace_mode { 34.0 } else { 0.0 }
        + if state.regex_error.is_some() { 22.0 } else { 0.0 };
    let body_h = (geom.height - overhead).max(160.0);
    let results_h = (body_h * RESULTS_SPLIT_RATIO).floor();
    let preview_h = (body_h - results_h).max(60.0);
    let node: NodeKey = make_key("kode/overlay/find_in_files");
    writer.container(node, context.styles.shell.dock.body, |w| {
        emit_dialog_header(w, context, node, state, actions);
        emit_query_bar(w, context, node, state);
        emit_filter_and_replace_bars(
            w,
            context,
            node,
            state,
            actions.focus_include,
            actions.focus_exclude,
            actions.focus_replace,
        );
        emit_dialog_divider(w, context, node.child(18));
        emit_dialog_results(w, context, node, state, actions, results_h);
        emit_dialog_divider(w, context, node.child(19));
        emit_preview_pane(
            w,
            context,
            node,
            state.hits.get(state.selected_index),
            state.preview_context,
            preview_h,
        );
        emit_dialog_divider(w, context, node.child(29));
        emit_dialog_footer(w, context, node, state, actions);
    });
}

fn emit_dialog_divider(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.splitters.horizontal_line);
    writer.end();
}

fn emit_dialog_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
) {
    let title = crate::workbench_app::i18n::tr(if state.replace_mode {
        "common-find-title-replace"
    } else {
        "common-find-title-find"
    });
    writer.begin_container(node.child(1), context.styles.shell.dock.header);
    apply_fixed_h(writer, 38.0);
    writer.container(node.child(2), context.styles.shell.frame.fit_row, |lw| {
        lw.text_styled(node.child(3), context.styles.text.title, &title);
    });
    spacer(writer, context, node.child(4));
    emit_scope_pills(
        writer,
        context,
        node.child(11),
        state.view_state.modal.scope,
        actions.scope_actions,
    );
    if let Some(dismiss) = actions.dismiss {
        icon_button(
            writer,
            node.child(12),
            context.styles.shell.controls.header_icon_button,
            KodeIcon::Close,
            context.styles.text.muted,
            dismiss,
        );
    }
    writer.end();
}

fn emit_dialog_results(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
    results_h: f32,
) {
    let list_style = if state.view_state.refreshing || state.results_stale {
        context.styles.search_panel.dimmed_results
    } else {
        context.styles.shell.dock.body
    };
    writer.begin_container(node.child(10), list_style);
    apply_fixed_h(writer, results_h);
    if state.hits.is_empty() {
        writer.container(node.child(100), context.styles.shell.dock.tree_row, |rw| {
            let empty = crate::workbench_app::i18n::tr("common-find-empty");
            rw.text_styled(node.child(101), context.styles.text.dim, &empty);
        });
        writer.end();
        return;
    }
    let rows = grouped::build_grouped_result_rows(state.hits);
    let max_rows = ((results_h / 26.0).floor() as usize).max(1);
    let replacement = state.view_state.replace.replacement.as_str();
    for (slot, row) in rows.iter().take(max_rows).enumerate() {
        let row_node = node.child(100 + slot as u64);
        match row {
            grouped::FindResultRow::FileHeader { path, count } => {
                writer.container(row_node, context.styles.shell.dock.header, |rw| {
                    rw.text_styled(row_node.child(1), context.styles.text.title, path);
                    let badge = format!("({count})");
                    rw.text_styled(row_node.child(2), context.styles.text.dim, &badge);
                });
            }
            grouped::FindResultRow::Hit { hit, ordinal } => {
                let row_style = if *ordinal == state.selected_index {
                    context.styles.shell.dock.tree_row_selected
                } else {
                    context.styles.shell.dock.tree_row
                };
                let snippet = if hit.snippet.is_empty() {
                    hit.matched_text.as_str()
                } else {
                    hit.snippet.as_ref()
                };
                let loc = format!("{}:{}", hit.path, hit.line);
                writer.begin_container(row_node, row_style);
                if let Some(route) = actions.open_location_route {
                    let loc_id = context.intern_location(&hit.path, hit.line, hit.column);
                    writer.on_click(route.bind(loc_id));
                }
                writer.text_styled(row_node.child(1), context.styles.text.body, &loc);
                writer.text_styled(row_node.child(2), context.styles.text.muted, snippet);
                if state.replace_mode {
                    let preview = build_modal_row_replace_preview(
                        state.query,
                        replacement,
                        &hit.matched_text,
                        ReplacePreviewOptions {
                            case_sensitive: context.shell.search_case_sensitive,
                            is_regex: context.shell.search_regex,
                        },
                    );
                    let old_lbl = format!("  {} → ", preview.old_text);
                    writer.text_styled(row_node.child(3), context.styles.text.error, &old_lbl);
                    writer.text_styled(
                        row_node.child(4),
                        context.styles.text.accent,
                        &preview.new_text,
                    );
                }
                writer.end();
            }
        }
    }
    writer.end();
}

fn emit_dialog_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
) {
    let status = format_dialog_footer_status(state);
    let controls = &context.styles.shell.controls;
    let can_replace = state.replace_enabled
        && !state.results_stale
        && state.regex_error.is_none()
        && !state.hits.is_empty();
    writer.begin_container(node.child(30), context.styles.shell.dock.header);
    apply_fixed_h(writer, 42.0);
    writer.text_styled(node.child(31), context.styles.text.dim, &status);
    spacer(writer, context, node.child(40));
    writer.container(node.child(41), context.styles.shell.frame.fit_row, |fw| {
        if let Some(act) = actions.open_in_dock {
            let label = crate::workbench_app::i18n::tr("common-find-open-dock");
            text_button(fw, node.child(32), controls.button_for(&label, false), &label, context.styles.text.body, act);
        }
        if let Some(act) = actions.open_in_editor_tab {
            let label = crate::workbench_app::i18n::tr("common-find-open-tab");
            text_button(fw, node.child(34), controls.button_for(&label, false), &label, context.styles.text.body, act);
        }
        if state.replace_mode {
            emit_footer_replace_button(fw, context, node.child(36), can_replace, actions.replace_all);
        }
        if let Some(act) = actions.dismiss {
            let label = crate::workbench_app::i18n::tr("common-close");
            text_button(fw, node.child(38), controls.button_for(&label, false), &label, context.styles.text.muted, act);
        }
    });
    writer.end();
}

fn format_dialog_footer_status(state: &FindInFilesDialogState<'_>) -> String {
    if state.view_state.refreshing || state.results_stale {
        let opacity = format!("{SEARCH_DIM_OPACITY:.2}");
        crate::workbench_app::i18n::tr_args(
            "common-find-status-refreshing",
            &[
                ("count", kode_core::i18n::ArgValue::Int(state.hits.len() as i64)),
                ("opacity", kode_core::i18n::ArgValue::Str(&opacity)),
            ],
        )
    } else {
        crate::workbench_app::i18n::tr_args(
            "common-find-status-count",
            &[("count", kode_core::i18n::ArgValue::Int(state.hits.len() as i64))],
        )
    }
}

fn emit_footer_replace_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    can_replace: bool,
    replace_all: Option<BoundAction>,
) {
    let controls = &context.styles.shell.controls;
    let label = crate::workbench_app::i18n::tr("common-find-replace-all");
    if can_replace && let Some(act) = replace_all {
        text_button(writer, node, controls.button_for(&label, true), &label, context.styles.text.white, act);
    } else {
        writer.container(node, controls.button_for(&label, false), |bw| {
            bw.text_styled(node.child(1), context.styles.text.dim, &label);
        });
    }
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
