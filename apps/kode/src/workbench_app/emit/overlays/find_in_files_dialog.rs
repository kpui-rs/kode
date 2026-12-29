// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style floating `Find in Files` dialog geometry, `.kode-search` virtual tab builder,
//! and zero-I/O preview emitter.

use crate::icons::KodeIcon;
use kode_core::search::{BROWSE_DELAY_MS, SEARCH_DELAY_MS, SearchHit, SearchScopeKind};
use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SlotWriter};

use crate::search_panel::view_state::{
    SEARCH_DIM_OPACITY, SearchPanelViewState, regex_pattern_error,
};
use crate::workbench_app::emit::common::{
    RenderContext, command_action, icon_button, key as make_key, spacer, text_button,
};
use crate::workbench_app::messages::Command;

#[path = "find_in_files_dialog/grouped.rs"]
mod grouped;

#[cfg_attr(
    not(test),
    allow(unused_imports, reason = "Shared geometry token for Replace All modal")
)]
pub(crate) use crate::workbench_app::chrome::tokens::{
    FIND_DIALOG_DEFAULT_HEIGHT_PX, FIND_DIALOG_DEFAULT_WIDTH_PX, FIND_DIALOG_MIN_HEIGHT_PX,
    FIND_DIALOG_MIN_WIDTH_PX, FIND_DIALOG_RADIUS_PX,
    FIND_PREVIEW_SPLIT_RATIO as PREVIEW_SPLIT_RATIO,
    FIND_RESULTS_SPLIT_RATIO as RESULTS_SPLIT_RATIO,
};
#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::FIND_REPLACE_CONFIRM_WIDTH_PX as REPLACE_CONFIRM_CARD_WIDTH_PX;
/// Virtual tab suffix identifying an opened Search Editor snapshot.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Used by build_search_editor_snapshot helper")
)]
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

/// Action bundle bound into the floating `Find in Files` modal footer and rows.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FindDialogActions {
    pub(crate) dismiss: Option<BoundAction>,
    pub(crate) open_in_dock: Option<BoundAction>,
    pub(crate) open_in_editor_tab: Option<BoundAction>,
    pub(crate) replace_all: Option<BoundAction>,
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
    let body_h = (geom.height - 122.0).max(160.0);
    let results_h = (body_h * RESULTS_SPLIT_RATIO).floor();
    let preview_h = (body_h - results_h).max(60.0);
    let node: NodeKey = make_key("kode/overlay/find_in_files");
    writer.container(node, context.styles.shell.dock.body, |w| {
        emit_dialog_header(w, context, node, state, actions);
        emit_dialog_query_bar(w, context, node, state);
        emit_dialog_divider(w, context, node.child(18));
        emit_dialog_results(w, context, node, state, results_h);
        emit_dialog_divider(w, context, node.child(19));
        emit_dialog_preview(w, context, node, state, preview_h);
        emit_dialog_divider(w, context, node.child(29));
        emit_dialog_footer(w, context, node, state, actions);
    });
}

/// Applies an in-flow fixed height override without setting `OVERLAY_OFFSET`.
fn apply_fixed_h(writer: &mut SlotWriter, height_px: f32) {
    if let Ok(ov) =
        LayoutOverride::new_checked(0.0, height_px, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(ov);
    }
}

/// Emits a 1px horizontal divider separating modal sections.
fn emit_dialog_divider(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.splitters.horizontal_line);
    writer.end();
}

/// Emits the full-width dialog header with localized title, scope label, and close icon button.
fn emit_dialog_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
) {
    let scope_owned;
    let scope_label = match &state.view_state.scope.kind {
        SearchScopeKind::Project => {
            scope_owned = crate::workbench_app::i18n::tr("common-find-scope-project");
            scope_owned.as_str()
        }
        SearchScopeKind::Directory(dir) => dir.as_str(),
        SearchScopeKind::OpenOnly => {
            scope_owned = crate::workbench_app::i18n::tr("common-find-scope-open");
            scope_owned.as_str()
        }
    };
    let title = crate::workbench_app::i18n::tr(if state.replace_mode {
        "common-find-title-replace"
    } else {
        "common-find-title-find"
    });
    writer.begin_container(node.child(1), context.styles.shell.dock.header);
    apply_fixed_h(writer, 38.0);
    writer.container(node.child(2), context.styles.shell.frame.fit_row, |lw| {
        lw.text_styled(node.child(3), context.styles.text.title, &title);
        lw.text_styled(node.child(4), context.styles.text.muted, scope_label);
        if let Some(mask) = state.view_state.scope.file_mask.as_deref() {
            lw.text_styled(node.child(11), context.styles.text.dim, mask);
        }
    });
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

/// Emits the styled search input bar and `Aa` / `\b` / `.*` matching chips.
fn emit_dialog_query_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
) {
    writer.begin_container(node.child(5), context.styles.shell.dock.header);
    apply_fixed_h(writer, 38.0);
    writer.begin_container(node.child(6), context.styles.shell.dock.input);
    writer.on_click(command_action(context, Command::FocusSearch));
    writer.icon_source(node.child(7), KodeIcon::Search.source(), context.styles.text.muted);
    if state.query.is_empty() {
        let ph = crate::workbench_app::i18n::tr("common-find-placeholder");
        writer.text_styled(node.child(8), context.styles.text.dim, &ph);
    } else {
        writer.text_styled(node.child(8), context.styles.text.body, state.query);
    }
    writer.end();
    let chips = [
        (
            "Aa",
            context.shell.search_case_sensitive,
            Command::ToggleSearchCase,
        ),
        (
            "\\b",
            context.shell.search_whole_word,
            Command::ToggleSearchWholeWord,
        ),
        (".*", context.shell.search_regex, Command::ToggleSearchRegex),
    ];
    writer.container(node.child(9), context.styles.shell.frame.fit_row, |cw| {
        for (idx, (label, active, cmd)) in chips.into_iter().enumerate() {
            let style = if active {
                context.styles.search_panel.chip_active
            } else {
                context.styles.search_panel.chip_idle
            };
            let text_style = if active {
                context.styles.text.white
            } else {
                context.styles.text.muted
            };
            text_button(
                cw,
                node.child(50 + idx as u64),
                style,
                label,
                text_style,
                command_action(context, cmd),
            );
        }
        if context.shell.search_regex
            && let Some(error) = regex_pattern_error(state.query)
        {
            cw.text_styled(node.child(60), context.styles.text.error, &error);
        }
    });
    writer.end();
}

/// Emits the top 45% results list with an explicit fixed height so empty states never collapse.
fn emit_dialog_results(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    results_h: f32,
) {
    let list_style = if state.view_state.refreshing {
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
    } else {
        let rows = grouped::build_grouped_result_rows(state.hits);
        let max_rows = ((results_h / 26.0).floor() as usize).max(1);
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
                    writer.container(row_node, row_style, |rw| {
                        rw.text_styled(row_node.child(1), context.styles.text.body, &loc);
                        rw.text_styled(row_node.child(2), context.styles.text.muted, snippet);
                    });
                }
            }
        }
    }
    writer.end();
}

/// Emits the bottom 55% live code preview pane using strictly precomputed in-memory snippets.
fn emit_dialog_preview(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    preview_h: f32,
) {
    writer.begin_container(node.child(20), context.styles.shell.dock.body);
    apply_fixed_h(writer, preview_h);
    if let Some(selected) = state.hits.get(state.selected_index) {
        let header = format!("{}:{}", selected.path, selected.line);
        writer.container(node.child(21), context.styles.shell.dock.header, |hw| {
            hw.text_styled(node.child(22), context.styles.text.title, &header);
        });
        let body = if selected.snippet.is_empty() {
            selected.matched_text.as_str()
        } else {
            selected.snippet.as_ref()
        };
        writer.container(node.child(23), context.styles.shell.dock.tree_row, |bw| {
            bw.text_styled(node.child(24), context.styles.text.body, body);
        });
    } else {
        writer.container(node.child(21), context.styles.shell.dock.tree_row, |pw| {
            let empty = crate::workbench_app::i18n::tr("common-find-no-selection");
            pw.text_styled(node.child(22), context.styles.text.dim, &empty);
        });
    }
    writer.end();
}

/// Emits the full-width dialog footer with match count and non-overlapping pill action buttons.
fn emit_dialog_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
) {
    let status = if state.view_state.refreshing {
        let opacity = format!("{SEARCH_DIM_OPACITY:.2}");
        crate::workbench_app::i18n::tr_args(
            "common-find-status-refreshing",
            &[
                (
                    "count",
                    kode_core::i18n::ArgValue::Int(state.hits.len() as i64),
                ),
                ("opacity", kode_core::i18n::ArgValue::Str(&opacity)),
            ],
        )
    } else {
        crate::workbench_app::i18n::tr_args(
            "common-find-status-count",
            &[(
                "count",
                kode_core::i18n::ArgValue::Int(state.hits.len() as i64),
            )],
        )
    };
    let controls = &context.styles.shell.controls;
    writer.begin_container(node.child(30), context.styles.shell.dock.header);
    apply_fixed_h(writer, 42.0);
    writer.text_styled(node.child(31), context.styles.text.dim, &status);
    spacer(writer, context, node.child(40));
    writer.container(node.child(41), context.styles.shell.frame.fit_row, |fw| {
        if let Some(act) = actions.open_in_dock {
            let label = crate::workbench_app::i18n::tr("common-find-open-dock");
            text_button(
                fw,
                node.child(32),
                controls.button_for(&label, false),
                &label,
                context.styles.text.body,
                act,
            );
        }
        if let Some(act) = actions.open_in_editor_tab {
            let label = crate::workbench_app::i18n::tr("common-find-open-tab");
            text_button(
                fw,
                node.child(34),
                controls.button_for(&label, false),
                &label,
                context.styles.text.body,
                act,
            );
        }
        if state.replace_mode
            && let Some(act) = actions.replace_all
        {
            let label = crate::workbench_app::i18n::tr("common-find-replace-all");
            text_button(
                fw,
                node.child(36),
                controls.button_for(&label, true),
                &label,
                context.styles.text.white,
                act,
            );
        }
        if let Some(act) = actions.dismiss {
            let label = crate::workbench_app::i18n::tr("common-close");
            text_button(
                fw,
                node.child(38),
                controls.button_for(&label, false),
                &label,
                context.styles.text.muted,
                act,
            );
        }
    });
    writer.end();
}

/// Builds a virtual `.kode-search` tab title and formatted text snapshot for `Open in Editor`.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Helper for opening search results in editor tab")
)]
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
