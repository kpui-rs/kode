// @author kongweiguang
#![deny(unsafe_code)]

//! Side-by-side 2-pane Split Editor emission with independent tab bars and focus accents.

use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter, StyleId, TextHighlight};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::super::common::{
    RenderContext, command_action, icon_button, icon_source_button, key, text_button,
};
use crate::icons::KodeIcon;
use super::gutter_bars::{GitGutterSnapshot, GitLineStatus, emit_gutter_bar};
use super::helpers::{
    clip_line_window_with_bounds, emit_styled_text_with_highlights, resolve_line_scroll_col,
};
use super::highlight_styles::EditorHighlightStyles;
use super::highlights::{HighlightBudget, LineOverlayRanges, compute_slice_highlights};
use super::tabs::{emit_tab_in_pane, fit_tab_label_chars, max_tab_label_chars, visible_tab_window};
use crate::workbench_app::controller::split_groups::{
    DEFAULT_SPLIT_RATIO, EditorGroupId, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO,
};
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::{EditorLineView, SyntaxSpanView, TabView};

/// Deterministic semantic key for the vertical split divider (reserved for Wave 10 drag wiring).
pub(crate) const SPLIT_DIVIDER_KEY: NodeKey = NodeKey::from_str("kode/editor/split-divider");

/// Logical width of the vertical divider separating Primary and Secondary panes.
pub(crate) use crate::workbench_app::chrome::tokens::SPLIT_DIVIDER_WIDTH_PX;

/// Returns the semantic container key for one split pane.
pub(crate) const fn split_pane_node_key(group: EditorGroupId) -> NodeKey {
    match group {
        EditorGroupId::Primary => key("kode/editor/split/primary"),
        EditorGroupId::Secondary => key("kode/editor/split/secondary"),
    }
}

/// Returns the semantic tab-bar key for one split pane.
pub(crate) const fn split_tabbar_node_key(group: EditorGroupId) -> NodeKey {
    match group {
        EditorGroupId::Primary => key("kode/editor/split/primary/tabbar"),
        EditorGroupId::Secondary => key("kode/editor/split/secondary/tabbar"),
    }
}

/// Returns the semantic code-surface key for one split pane.
pub(crate) const fn split_surface_node_key(group: EditorGroupId) -> NodeKey {
    match group {
        EditorGroupId::Primary => key("kode/editor/split/primary/surface"),
        EditorGroupId::Secondary => key("kode/editor/split/secondary/surface"),
    }
}

/// Independent view projection rendered inside one pane of the 2-pane split editor.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SplitPaneProps<'a> {
    pub(crate) group_id: EditorGroupId,
    pub(crate) focused: bool,
    pub(crate) tabs: &'a [TabView],
    pub(crate) active_path: &'a str,
    pub(crate) lines: &'a [EditorLineView],
    #[allow(dead_code, reason = "Document line count metadata carried by SplitPaneProps for split-pane scrollbar geometry.")]
    pub(crate) total_lines: u64,
    pub(crate) scroll_col: usize,
    pub(crate) cursor_line: u64,
    pub(crate) has_document: bool,
    pub(crate) error: Option<&'a str>,
    pub(crate) selection: Option<(u64, u64)>,
    pub(crate) find_matches: &'a [(u64, u64)],
    pub(crate) active_find: Option<(u64, u64)>,
    pub(crate) bracket_pair: Option<(u64, u64)>,
    pub(crate) git_gutter: Option<&'a GitGutterSnapshot>,
    pub(crate) active_doc_rev: u64,
    pub(crate) active_repo_gen: u64,
    pub(crate) focus_action: Option<BoundAction>,
    pub(crate) tab_context_route: Option<Route<u64>>,
    pub(crate) pane_width_px: Option<f32>,
}

/// Complete projection for emitting `Primary | 1px divider | Secondary`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SplitEditorProps<'a> {
    pub(crate) ratio: f32,
    pub(crate) primary: SplitPaneProps<'a>,
    pub(crate) secondary: SplitPaneProps<'a>,
    pub(crate) highlight_styles: Option<&'a EditorHighlightStyles>,
    pub(crate) divider_style: Option<StyleId>,
    pub(crate) divider_action: Option<BoundAction>,
}

/// Splits `total_width_px` into clamped `(primary_w, secondary_w)` excluding the 1px divider.
pub(crate) fn compute_split_pane_widths(total_width_px: f32, ratio: f32) -> (f32, f32) {
    let clamped = if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        DEFAULT_SPLIT_RATIO
    };
    let usable = if total_width_px.is_finite() {
        (total_width_px - SPLIT_DIVIDER_WIDTH_PX).max(0.0)
    } else {
        0.0
    };
    let primary_w = (usable * clamped).round();
    (primary_w, (usable - primary_w).max(0.0))
}

fn estimated_editor_width_px(context: &RenderContext<'_>) -> f32 {
    let left = if context.left_visible { 270.0 } else { 0.0 };
    let right = if context.right_visible { 286.0 } else { 0.0 };
    (context.viewport.width.0 - 94.0 - left - right).max(160.0)
}

fn apply_fixed_width(writer: &mut SlotWriter, width_px: f32) {
    if width_px.is_finite()
        && width_px > 0.0
        && let Ok(ov) =
            LayoutOverride::new_checked(width_px, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(ov);
    }
}

/// Emits side-by-side Primary and Secondary editor panes separated by a draggable-ready divider.
pub(crate) fn emit_split_editor(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    props: &SplitEditorProps<'_>,
) {
    let fallback = EditorHighlightStyles::fallback_from_chrome(context.styles);
    let hl_styles = props.highlight_styles.unwrap_or(&fallback);
    let (def_l, def_r) = compute_split_pane_widths(estimated_editor_width_px(context), props.ratio);
    let primary_w = props.primary.pane_width_px.unwrap_or(def_l);
    let secondary_w = props.secondary.pane_width_px.unwrap_or(def_r);
    writer.container(
        key("kode/editor/split/root"),
        context.styles.shell.frame.body,
        |writer| {
            emit_pane(writer, context, &props.primary, primary_w, hl_styles);
            emit_divider(writer, context, props.divider_style, props.divider_action);
            emit_pane(writer, context, &props.secondary, secondary_w, hl_styles);
        },
    );
}

fn emit_divider(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    divider_style: Option<StyleId>,
    divider_action: Option<BoundAction>,
) {
    let style = divider_style.unwrap_or(context.styles.shell.editor.tab_accent_idle);
    writer.begin_container(SPLIT_DIVIDER_KEY, style);
    apply_fixed_width(writer, SPLIT_DIVIDER_WIDTH_PX);
    if let Some(action) = divider_action {
        writer.on_click(action);
    }
    writer.end();
}

fn emit_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    pane_width_px: f32,
    hl_styles: &EditorHighlightStyles,
) {
    let pane_key = split_pane_node_key(pane.group_id);
    writer.begin_container(pane_key, context.styles.shell.editor.card);
    apply_fixed_width(writer, pane_width_px);
    let bar_style = if pane.focused {
        context.styles.shell.editor.tab_accent
    } else {
        context.styles.shell.editor.tab_accent_inactive
    };
    writer.begin_container(pane_key.child(1), bar_style);
    writer.end();
    emit_pane_tabbar(writer, context, pane, pane_width_px);
    emit_pane_surface(writer, context, pane, pane_width_px, hl_styles);
    writer.end();
}

fn emit_pane_tabbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    pane_width_px: f32,
) {
    let node = split_tabbar_node_key(pane.group_id);
    let focus_action = pane
        .focus_action
        .unwrap_or_else(|| command_action(context, Command::FocusEditor));
    writer.begin_container(node, context.styles.shell.editor.tabbar);
    writer.on_click(focus_action);
    writer.container(
        node.child(1),
        context.styles.shell.editor.tabs_scroll,
        |writer| {
            let label_cap = max_tab_label_chars(pane_width_px, pane.tabs.len().max(1));
            let available = (pane_width_px - 64.0).max(56.0);
            let (range, hidden) = visible_tab_window(pane.tabs, available, label_cap);
            let active_rail = if hidden > 0 {
                (available - 30.0).max(56.0)
            } else {
                available
            };
            for tab in &pane.tabs[range] {
                let cap = if tab.active {
                    fit_tab_label_chars(&tab.label, label_cap, active_rail)
                } else {
                    label_cap
                };
                let ctx_action = pane
                    .tab_context_route
                    .as_ref()
                    .map(|r| r.bind(tab.view_id.raw()));
                emit_tab_in_pane(
                    writer,
                    context,
                    tab,
                    node.child(1),
                    cap,
                    pane.focused,
                    ctx_action,
                );
            }
            if hidden > 0 {
                let badge = format!("+{hidden}");
                text_button(
                    writer,
                    node.child(1).child(999_999),
                    context.styles.shell.controls.button,
                    &badge,
                    context.styles.text.dim,
                    focus_action,
                );
            }
        },
    );
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_actions,
        |writer| {
            icon_button(
                writer,
                node.child(3),
                context.styles.shell.controls.icon_button,
                KodeIcon::Plus,
                context.styles.text.muted,
                command_action(context, Command::NewTab),
            );
            if pane.group_id == EditorGroupId::Secondary {
                icon_source_button(
                    writer,
                    node.child(4),
                    context.styles.shell.controls.icon_button,
                    KodeIcon::DiffSideBySide.source(),
                    context.styles.text.muted,
                    command_action(context, Command::SplitEditor),
                );
            }
        },
    );
    writer.end();
}

fn emit_pane_surface(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    pane_width_px: f32,
    hl_styles: &EditorHighlightStyles,
) {
    let surface_key = split_surface_node_key(pane.group_id);
    let focus_action = pane
        .focus_action
        .unwrap_or_else(|| command_action(context, Command::FocusEditor));
    let mut hl_budget = HighlightBudget::new();
    let cell = crate::workbench_app::font_metrics::mono_cell_width_px(
        crate::theme::metrics::CODE_FONT,
    );
    let max_cols = ((pane_width_px - 88.0).max(100.0) / cell).floor().max(16.0) as usize;
    writer.begin_container(surface_key, context.styles.shell.editor.surface);
    writer.on_click(focus_action);
    let lines_node = surface_key.child(10);
    writer.container(
        lines_node,
        context.styles.shell.editor.lines_col,
        |writer| {
            if !pane.has_document {
                let msg = crate::workbench_app::i18n::tr("editor-empty-open-file");
                writer.text_styled(lines_node.child(1), context.styles.text.dim, &msg);
            } else if let Some(error) = pane.error {
                writer.text_styled(lines_node.child(2), context.styles.text.error, error);
            } else if pane.lines.is_empty() {
                let msg = crate::workbench_app::i18n::tr("editor-empty-file");
                writer.text_styled(lines_node.child(3), context.styles.text.dim, &msg);
            } else {
                emit_pane_lines(
                    writer,
                    context,
                    pane,
                    lines_node,
                    max_cols,
                    hl_styles,
                    &mut hl_budget,
                );
            }
        },
    );
    writer.end();
}

fn emit_pane_lines(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pane: &SplitPaneProps<'_>,
    lines_node: NodeKey,
    max_cols: usize,
    hl_styles: &EditorHighlightStyles,
    hl_budget: &mut HighlightBudget,
) {
    let row_budget = context.view.pane_heights.editor_visible_lines_with_row_height(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        context.editor_font_tier.row_height_px,
    ) as usize;
    let word_occurrence = super::word_highlight::active_word_under_caret(pane.lines, pane.cursor_line);
    let overlays = LineOverlayRanges {
        selection: pane.selection,
        extra_selections: &[],
        selection_focused: context.shell.window_focused && pane.focused,
        word_occurrence: word_occurrence.as_deref(),
        find_matches: pane.find_matches,
        active_find: pane.active_find,
        bracket_pair: pane.bracket_pair,
        hover_link: pane.focused.then(|| context.lsp_bridge.and_then(|b| b.pointer_hover()).map(|h| (h.start, h.end))).flatten(),
        diagnostics: &context.view.problems_current,
        active_path: pane.active_path,
    };
    for (idx, line) in pane.lines.iter().enumerate() {
        if row_budget > 0 && idx >= row_budget {
            break;
        }
        let scroll_col = resolve_line_scroll_col(line, pane.scroll_col, max_cols);
        let (vis_text, vis_spans, byte_start, byte_end) =
            clip_line_window_with_bounds(&line.text, &line.spans, scroll_col, max_cols);
        let local_cursor = line
            .cursor_in_slice
            .filter(|&c| c >= byte_start && c <= byte_end)
            .map(|c| c - byte_start);
        let row_hl = compute_slice_highlights(
            line,
            vis_text,
            byte_start,
            overlays,
            hl_styles,
            hl_budget.remaining(),
        );
        hl_budget.consume(row_hl.len());
        let git_status = pane.git_gutter.and_then(|snap| {
            snap.status_for_line(pane.active_doc_rev, pane.active_repo_gen, line.number)
        });
        emit_pane_row(
            writer,
            context,
            PaneRowEmission {
                node: lines_node.child(100 + line.number),
                line_number: line.number,
                active: pane.focused && line.number == pane.cursor_line,
                text: vis_text,
                spans: &vis_spans,
                highlights: &row_hl,
                local_cursor,
                git_status,
                gutter_w: super::guides::gutter_width_px(
                    pane.total_lines,
                    crate::workbench_app::font_metrics::mono_cell_width_px(
                        f32::from(context.shell.settings.font_size.max(8)),
                    ),
                ),
                hl_styles,
            },
        );
    }
}

struct PaneRowEmission<'a> {
    node: NodeKey,
    line_number: u64,
    active: bool,
    text: &'a str,
    spans: &'a [SyntaxSpanView],
    highlights: &'a [TextHighlight],
    local_cursor: Option<usize>,
    git_status: Option<GitLineStatus>,
    gutter_w: f32,
    hl_styles: &'a EditorHighlightStyles,
}

fn emit_pane_row(writer: &mut SlotWriter, context: &RenderContext<'_>, row: PaneRowEmission<'_>) {
    let row_style = if row.active {
        context.editor_font_tier.row_active
    } else {
        context.editor_font_tier.row
    };
    writer.begin_container(row.node, row_style);
    // Gutter slot order matches main editor: line number -> 16px fold slot -> 7px Git bar slot.
    writer.begin_container(row.node.child(1), context.editor_font_tier.gutter);
    apply_fixed_width(writer, row.gutter_w);
    if context.shell.settings.line_numbers {
        let number = row.line_number.to_string();
        let style = if row.active {
            context.editor_font_tier.gutter_active
        } else {
            context.editor_font_tier.gutter_dim
        };
        writer.text_styled(row.node.child(2), style, &number);
    }
    writer.begin_container(row.node.child(8), context.editor_font_tier.fold_slot);
    writer.end();
    writer.begin_container(row.node.child(7), context.styles.shell.frame.fit_row);
    apply_fixed_width(writer, 7.0);
    if let Some(status) = row.git_status {
        emit_gutter_bar(writer, row.node.child(7).child(1), status, row.hl_styles);
    }
    writer.end();
    writer.end();
    writer.container(
        row.node.child(3),
        context.editor_font_tier.code_layer,
        |writer| {
            let caret_hl = row.local_cursor.filter(|_| row.active).map(|byte| {
                TextHighlight::caret(
                    snap_caret_byte(row.text, byte) as u32,
                    context.editor_font_tier.caret,
                )
            });
            if row.text.is_empty() {
                writer.text_static(row.node.child(4), context.editor_font_tier.syntax.body, "");
                if let Some(hl) = caret_hl {
                    writer.text_highlights(&[hl]);
                }
            } else if let Some(hl) = caret_hl {
                let mut combined = Vec::with_capacity(row.highlights.len() + 1);
                combined.extend_from_slice(row.highlights);
                combined.push(hl);
                emit_styled_text_with_highlights(
                    writer,
                    row.node.child(4),
                    row.text,
                    row.spans,
                    &context.editor_font_tier.syntax,
                    &combined,
                );
            } else {
                emit_styled_text_with_highlights(
                    writer,
                    row.node.child(4),
                    row.text,
                    row.spans,
                    &context.editor_font_tier.syntax,
                    row.highlights,
                );
            }
        },
    );
    writer.end();
}

fn snap_caret_byte(text: &str, cursor_byte: usize) -> usize {
    if text.is_empty() || cursor_byte == 0 {
        return 0;
    }
    let bounds = compute_grapheme_boundaries(text);
    let idx = bounds.partition_point(|&b| b <= cursor_byte.min(text.len()));
    if idx == 0 { 0 } else { bounds[idx - 1] }
}

#[cfg(test)]
mod tests;
