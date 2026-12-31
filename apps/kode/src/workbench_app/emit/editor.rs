// @author kongweiguang

//! Center editor card with registry tabs, dirty dot, active caret, and scrollbar.

pub(crate) mod blame_gutter;
pub(crate) mod blame_ui;
pub(crate) mod conflict_bar;
pub(crate) mod decorations;
mod editor_a11y;
mod find_bar;
mod find_bar_layout;
pub(crate) mod find_card;
pub(crate) mod folding_minimap;
mod gutter_bars;
pub(crate) mod gutter_diff;
pub(crate) mod gutter_diff_popup;
pub(crate) mod gutter_lightbulb;
pub(crate) mod guides;
mod helpers;
mod highlight_styles;
mod highlights;
pub(crate) mod ime_preedit;
pub(crate) mod inlay_hints;
pub(crate) mod missing_banner;
pub(crate) mod overview_ruler;
mod row_chrome;
pub(crate) mod split;
mod split_bridge;
pub(crate) mod sticky_scroll;
pub(crate) mod tab_menu;
pub(crate) mod tabs;
pub(crate) mod visible_lines;
pub(crate) mod welcome_page;
pub(crate) mod word_highlight;
#[cfg(test)]
mod tests_layout_hotfix;
#[cfg(test)]
mod tests_selection_gutter;
#[cfg(test)]
mod tests_diagnostics_folds;
#[cfg(test)]
mod tests_fold_chevron;

#[allow(unused_imports, reason = "Find/Replace overlay hooks")]
pub(crate) use self::find_bar::{FindBarActions, FindBarProps};
#[allow(unused_imports, reason = "Git gutter overlay hooks")]
pub(crate) use self::gutter_bars::{
    GitGutterSnapshot, GitLineStatus, GutterBarDescriptor, visible_gutter_bars,
};
#[cfg(test)]
pub(crate) use self::helpers::clip_line_window;
use self::helpers::{
    clip_line_window_with_bounds, emit_styled_text_with_selection, visible_editor_columns,
    wrap_line_window_with_bounds,
};
pub(crate) use self::helpers::{
    compute_editor_surface_width, editor_columns_for, resolve_line_scroll_col,
};
pub(crate) use self::highlight_styles::EditorHighlightStyles;
use self::highlights::{HighlightBudget, LineOverlayRanges, compute_slice_highlights};
use self::decorations::emit_column_ruler;
use self::row_chrome::emit_editor_chrome_strips;
use crate::workbench_app::input::splitters::layout_override_fixed_w;
#[cfg(test)]
pub(crate) use self::tabs::{fit_tab_label_chars, visible_tab_window};
pub(crate) use self::tabs::hidden_tabs;
use super::common::{RenderContext, command_action, key};
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::EditorLineView;
use crate::workbench_app::shell_state::{ActiveCenterSurface, CenterSurfaceInputs};
use kpui::prelude::{SemanticRole, SlotWriter, TextHighlight};

/// Emits the center editor island backed by `kpui_dock::DockTree` and `32px` underline tabs.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let inputs = CenterSurfaceInputs {
        diff_active: context.view.diff.is_some(),
        has_preview_snapshot: context.view.preview_snapshot.is_some(),
    };
    let surface = context.shell.active_center_surface(inputs);
    if surface == ActiveCenterSurface::Editor && context.split_secondary.is_some() {
        let (tree, panes) =
            crate::workbench_app::tabs_state::dock_panes::RecursiveSplitState::from_projection(
                &context.view.tabs,
                context.split_secondary,
            );
        if let Some(kpui::dock::DockNode::Split { .. }) = tree.node(tree.root())
            && let Some(sec) = context.split_secondary
            && panes.len() >= 2
        {
            split_bridge::emit_from_context(writer, context, sec);
            return;
        }
    }
    writer.begin_container(key("kode/editor/card"), context.styles.shell.editor.card);
    writer.a11y(SemanticRole::Pane, &crate::workbench_app::i18n::tr("editor-a11y-pane"));
    {
            tabs::emit_tabbar_v5(writer, context, key("kode/editor/tabbar"));
            missing_banner::emit_if_active(writer, context);
    find_card::emit_docked_find_bar_if_open(writer, context);
            match surface {
                ActiveCenterSurface::Diff => {
                    if let Some(diff_data) = &context.view.diff {
                        super::diff::emit(writer, context, diff_data);
                    }
                }
                ActiveCenterSurface::Preview => {
                    if let Some(snapshot) = context.view.preview_snapshot.as_ref() {
                        super::preview::emit(writer, context, snapshot);
                    }
                }
                ActiveCenterSurface::Editor if welcome_page::is_active(context) => {
                    welcome_page::emit(writer, context);
                }
                ActiveCenterSurface::Editor => {
                    let md_split = context
                        .view
                        .tabs
                        .iter()
                        .find(|tab| tab.active && tab.markdown)
                        .and_then(|tab| {
                            let eff = tabs::effective_markdown_preview_mode(context, tab);
                            (eff == crate::workbench_app::tabs_state::PreviewMode::Split)
                                .then_some(context.view.preview_snapshot.as_ref())
                                .flatten()
                        });
                    if let Some(snapshot) = md_split {
                        let split_half_w = ((compute_editor_surface_width(context) - 4.0) * 0.5).max(160.0);
                        writer.container(key("kode/editor/md-split"), context.styles.shell.editor.surface, |writer| {
                            emit_code_with_width(writer, context, Some(split_half_w));
                            writer.begin_container(key("kode/editor/md-split-gap"), context.styles.shell.git_diff.diff_divider_v);
                            writer.end();
                            super::preview::emit(writer, context, snapshot);
                        });
                    } else {
                        emit_code_with_width(writer, context, None);
                    }
                }
            }
    }
    writer.end();
}

/// Optional live overlay payload supplied by the Integration Owner when wired.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EditorOverlayInput<'a> {
    pub(crate) selection: Option<(u64, u64)>,
    pub(crate) find_matches: &'a [(u64, u64)],
    pub(crate) active_find: Option<(u64, u64)>,
    pub(crate) bracket_pair: Option<(u64, u64)>,
    pub(crate) git_gutter: Option<&'a GitGutterSnapshot>,
    pub(crate) active_doc_rev: u64,
    pub(crate) active_repo_gen: u64,
    pub(crate) highlight_styles: Option<&'a EditorHighlightStyles>,
    pub(crate) split_width_px: Option<f32>,
    pub(crate) exact_squiggles: &'a [crate::workbench_app::lsp::sync::DiagnosticSquiggle],
}

/// Emits code surface constrained to `split_width_px` when rendered inside Markdown Split.
fn emit_code_with_width(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    split_width_px: Option<f32>,
) {
    let overlay = EditorOverlayInput {
        selection: context.editor_selection,
        find_matches: context.editor_find_matches,
        active_find: context.editor_active_find,
        bracket_pair: context.editor_bracket_pair,
        git_gutter: gutter_diff::active_git_gutter(context),
        highlight_styles: Some(&context.styles.editor_highlights),
        split_width_px,
        exact_squiggles: context.diagnostics_fanout.map_or(&[], |f| f.editor_squiggles.as_slice()),
        ..EditorOverlayInput::default()
    };
    emit_code_with_overlays(writer, context, &overlay);
}

/// Emits the code surface with multi-layer highlights, Git gutter bars, and Find & Replace bar.
pub(crate) fn emit_code_with_overlays(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    overlay: &EditorOverlayInput<'_>,
) {
    let fallback_styles = EditorHighlightStyles::fallback_from_chrome(context.styles);
    let hl_styles = overlay.highlight_styles.unwrap_or(&fallback_styles);
    let mut hl_budget = HighlightBudget::new();
    let node = key("kode/editor/surface");
    writer.begin_container(node, context.styles.shell.editor.surface);
    writer.on_click(command_action(context, Command::FocusEditor));
    let doc_name = editor_a11y::editor_document_name(context);
    writer.a11y(SemanticRole::Document, &doc_name);
    if context.view.has_active_document && context.view.editor_error.is_none() {
        editor_a11y::with_cached_editor_a11y_value(
            &context.view.active_path,
            context.view.cursor_line,
            context.view.cursor_column,
            &context.view.editor_lines,
            |preview| {
                if !preview.is_empty() { writer.a11y_value(preview); }
            },
        );
    }
    let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
        context.shell.settings.font_size.max(8),
    ))
    .cell_width_px();
    let lines_node = node.child(10);
    writer.container(
        lines_node,
        context.styles.shell.editor.lines_col,
        |writer| {
            sticky_scroll::emit_sticky_headers(writer, context, lines_node, &context.view.sticky_headers);
            if let Some(error) = &context.view.editor_error {
                writer.text_styled(lines_node.child(2), context.styles.text.error, error);
            } else if !context.view.has_active_document {
                // Empty editor state is routed through centered `welcome_page::emit`; never emit
                // raw top-left fallback text from this surface.
            } else if context.view.editor_lines.is_empty() {
                let empty = crate::workbench_app::i18n::tr("editor-empty-file");
                writer.text_styled(lines_node.child(3), context.styles.text.dim, &empty);
            } else {
                visible_lines::emit_visible_lines(writer, context, lines_node, overlay, hl_styles, &mut hl_budget, cell_w);
            }
        },
    );
    let surface_h = context.view.pane_heights.editor_surface_height_px(context.viewport.height.0, context.drawer, context.diff_toolbar);
    emit_column_ruler(
        writer,
        context,
        node,
        surface_h,
        context.view.editor_scroll_col,
        cell_w,
        overlay.split_width_px.unwrap_or(0.0),
    );
    emit_editor_chrome_strips(writer, context, node, overlay.split_width_px);
    emit_editor_overlays_after_strips(writer, context, node, overlay);
    writer.end();
}
/// Returns remaining scrollable line budget after reserving pinned sticky headers.
pub(crate) fn editor_row_budget(context: &RenderContext<'_>) -> usize {
    let total = context.view.pane_heights.editor_visible_lines_with_row_height(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        context.editor_font_tier.row_height_px,
    ) as usize;
    if total == 0 {
        0
    } else {
        total.saturating_sub(context.view.sticky_headers.len()).max(1)
    }
}

/// Emits the active gutter diff popover strictly after chrome strips.
fn emit_editor_overlays_after_strips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    overlay: &EditorOverlayInput<'_>,
) {
    gutter_diff::emit_gutter_diff_popup_if_open(writer, context, node.child(90), overlay.git_gutter);
}

/// Emits one physical line (or bounded wrapped segments) with active-line caret bar.
#[allow(clippy::too_many_arguments, reason = "Zero-alloc row emission params")]
fn emit_line(
    writer: &mut SlotWriter, context: &RenderContext<'_>, line: &EditorLineView,
    parent: kpui::prelude::NodeKey, max_rows: usize, overlay: &EditorOverlayInput<'_>,
    hl_styles: &EditorHighlightStyles, hl_budget: &mut HighlightBudget,
    word_occurrence: Option<&str>, remaining_word_hits: &mut usize,
    scratch: &mut visible_lines::RowScratch,
    fold_chevron: Option<(bool, usize)>, indent_guides: &[folding_minimap::IndentGuide], cell_w: f32,
    conflict_row_style: Option<kpui::prelude::StyleId>,
) -> usize {
    let active = line.number == context.view.cursor_line;
    let max_cols = overlay.split_width_px.map_or_else(|| visible_editor_columns(context), helpers::visible_editor_columns_for_surface_width);
    let git_status = overlay.git_gutter.and_then(|snap| snap.status_for_line(overlay.active_doc_rev, overlay.active_repo_gen, line.number));
    let mut line_overlays = LineOverlayRanges {
        selection: overlay.selection,
        extra_selections: &context.shell.w6.editor_extra_selections,
        selection_focused: context.shell.window_focused,
        word_occurrence: (*remaining_word_hits > 0).then_some(word_occurrence).flatten(),
        max_word_hits: Some(*remaining_word_hits),
        find_matches: overlay.find_matches,
        active_find: overlay.active_find,
        bracket_pair: overlay.bracket_pair, hover_link: context.lsp_bridge.and_then(|b| b.pointer_hover()).map(|h| (h.start, h.end)),
        diagnostics: &context.view.problems_current,
        exact_squiggles: overlay.exact_squiggles,
        active_path: &context.view.active_path,
    };
    let diag_dot = context.diagnostics_fanout.and_then(|f| highlights::diagnostics::gutter_dot_for_line(f, line.number));
    if context.shell.settings.word_wrap {
        let segments = wrap_line_window_with_bounds(
            &line.text,
            &line.spans,
            max_cols,
            context.tab_spaces as usize,
        );
        let count = segments.len().min(max_rows.max(1));
        for (seg_idx, segment) in segments.into_iter().take(count).enumerate() {
            line_overlays.max_word_hits = Some(*remaining_word_hits);
            let local_cursor = active_caret_offset(line, segment.byte_start, segment.byte_end);
            let seg_highlights = compute_slice_highlights(line, segment.text, segment.byte_start, line_overlays, hl_styles, hl_budget.remaining());
            let used_word = seg_highlights.iter().filter(|h| h.style() == hl_styles.word_occurrence_bg).count();
            *remaining_word_hits = remaining_word_hits.saturating_sub(used_word);
            hl_budget.consume(seg_highlights.len());
            emit_visual_row(writer, context, RowEmission {
                node: kode_editor::visual_row_node_key(parent, line.number, seg_idx.min(u16::MAX as usize) as u16), line_number: line.number, active, show_number: seg_idx == 0,
                text: segment.text, full_line_text: &line.text, slice_byte_start: segment.byte_start,
                slice_start_doc: line.slice_start_byte.saturating_add(segment.byte_start as u64),
                spans: &segment.spans, highlights: &seg_highlights, local_cursor,
                git_status: (seg_idx == 0).then_some(git_status).flatten(), hl_styles,
                fold_chevron: (seg_idx == 0).then_some(fold_chevron).flatten(),
                indent_guides: if seg_idx == 0 { indent_guides } else { &[] }, scroll_col: 0, cell_w,
                conflict_row_style, diag_dot: (seg_idx == 0).then_some(diag_dot).flatten(),
                hover_link: line_overlays.hover_link,
            }, scratch);
        }
        return count;
    }
    let scroll_col = resolve_line_scroll_col(line, context.view.editor_scroll_col, max_cols);
    let (visible_text, visible_spans, byte_start, byte_end) = clip_line_window_with_bounds(&line.text, &line.spans, scroll_col, max_cols);
    let local_cursor = active_caret_offset(line, byte_start, byte_end);
    let row_highlights = compute_slice_highlights(line, visible_text, byte_start, line_overlays, hl_styles, hl_budget.remaining());
    let used_word = row_highlights.iter().filter(|h| h.style() == hl_styles.word_occurrence_bg).count();
    *remaining_word_hits = remaining_word_hits.saturating_sub(used_word);
    hl_budget.consume(row_highlights.len());
    emit_visual_row(writer, context, RowEmission {
        node: kode_editor::visual_row_node_key(parent, line.number, 0), line_number: line.number, active,
        show_number: true, text: visible_text, full_line_text: &line.text, slice_byte_start: byte_start,
        slice_start_doc: line.slice_start_byte.saturating_add(byte_start as u64),
        spans: &visible_spans, highlights: &row_highlights, local_cursor, git_status, hl_styles, fold_chevron,
        indent_guides, scroll_col, cell_w, conflict_row_style, diag_dot,
        hover_link: line_overlays.hover_link,
    }, scratch);
    1
}

/// Parameters describing one emitted visual editor row.
struct RowEmission<'a> {
    node: kpui::prelude::NodeKey,
    line_number: u64,
    active: bool,
    show_number: bool,
    text: &'a str,
    full_line_text: &'a str,
    slice_byte_start: usize,
    slice_start_doc: u64,
    spans: &'a [crate::workbench_app::model::SyntaxSpanView],
    highlights: &'a [TextHighlight],
    local_cursor: Option<usize>,
    git_status: Option<GitLineStatus>,
    hl_styles: &'a EditorHighlightStyles,
    fold_chevron: Option<(bool, usize)>,
    indent_guides: &'a [folding_minimap::IndentGuide],
    scroll_col: usize,
    cell_w: f32,
    conflict_row_style: Option<kpui::prelude::StyleId>,
    diag_dot: Option<crate::workbench_app::lsp::sync::DiagnosticSeverityKind>,
    hover_link: Option<(u64, u64)>,
}

/// Resolves the caret byte offset relative to `[byte_start, byte_end]` when inside that window.
fn active_caret_offset(line: &EditorLineView, byte_start: usize, byte_end: usize) -> Option<usize> {
    let cursor = line.cursor_in_slice?;
    (cursor >= byte_start && cursor <= byte_end).then(|| cursor - byte_start)
}

/// Emits a single 22px editor row with gutter, Git bar, syntax spans, highlights, and caret bar.
fn emit_visual_row(writer: &mut SlotWriter, context: &RenderContext<'_>, row: RowEmission<'_>, scratch: &mut visible_lines::RowScratch) {
    writer.begin_container(row.node, row.conflict_row_style.unwrap_or(if row.active { context.editor_font_tier.row_active } else { context.editor_font_tier.row }));
    let blame_open = blame_gutter::is_blame_gutter_active(context);
    let base_gutter_w = guides::gutter_width_px(context.view.editor_total_lines, row.cell_w);
    let line_num_col_w = guides::line_number_col_width_px(context.view.editor_total_lines, row.cell_w);
    let row_h = context.editor_font_tier.row_height_px;
    let total_gutter_w = if blame_open { base_gutter_w + blame_gutter::BLAME_GUTTER_WIDTH_PX } else { base_gutter_w };
    writer.begin_container(row.node.child(1), context.editor_font_tier.gutter); // blame -> num -> fold -> git (+ out-of-flow dot)
    if let Some(over) = layout_override_fixed_w(total_gutter_w) { writer.set_layout_override(over); }
    if blame_open {
        blame_gutter::emit_blame_gutter_cell(writer, context, row.node, row.line_number, row.show_number);
    }
    if context.shell.settings.line_numbers {
        let style = if row.active { context.editor_font_tier.gutter_active } else { context.editor_font_tier.gutter_dim };
        row_chrome::emit_line_number_col(writer, row.node.child(2), row_chrome::LineNumberColArgs {
            line_number: row.line_number, show_number: row.show_number, col_w: line_num_col_w, row_h, container_style: row.hl_styles.line_num_col, text_style: style,
        });
    }
    let emit_bulb = row.show_number && gutter_lightbulb::should_emit_lightbulb(context, row.line_number, row.active);
    let fold_slot_empty = row.fold_chevron.is_none();
    if let Some(sev) = row.diag_dot && (!emit_bulb || fold_slot_empty) {
        let dot_x = (total_gutter_w - row_chrome::GUTTER_RIGHT_CHROME_W - line_num_col_w - 6.0).max(if blame_open { blame_gutter::BLAME_GUTTER_WIDTH_PX + 1.0 } else { 2.0 });
        row_chrome::emit_gutter_diagnostic_dot(writer, context, row.node.child(10), sev, dot_x, row_h);
    }
    if let Some((collapsed, end_line)) = row.fold_chevron {
        row_chrome::emit_fold_chevron_svg(writer, row.node.child(8), row_chrome::FoldChevronArgs {
            line_number: row.line_number, collapsed, end_line, fold_slot_style: context.styles.shell.editor.tab_close,
            icon_style: if collapsed { context.editor_font_tier.gutter_active } else { context.editor_font_tier.gutter_dim },
            row_height_px: context.editor_font_tier.row_height_px, toggle_route: context.routes.w10.toggle_editor_fold,
        });
    } else { writer.begin_container(row.node.child(8), context.editor_font_tier.fold_slot); writer.end(); }
    row_chrome::emit_gutter_git_slot(
        writer,
        context,
        row.node.child(7),
        row.line_number,
        row.git_status,
        row.hl_styles,
    );
    if emit_bulb {
        gutter_lightbulb::emit_gutter_lightbulb(writer, context, gutter_lightbulb::GutterLightbulbArgs {
            line_number: row.line_number, fold_slot_empty, total_gutter_w, line_num_col_w, blame_open, row_h,
        });
    }
    writer.end();
    let slice_end_doc = row.slice_start_doc.saturating_add(row.text.len() as u64);
    let code_style = if row.hover_link.is_some_and(|(s, e)| s < slice_end_doc && e > row.slice_start_doc) {
        context.editor_font_tier.code_layer_link
    } else {
        context.editor_font_tier.code_layer
    };
    writer.container(row.node.child(3), code_style, |writer| {
        emit_row_code_layer(writer, context, &row, scratch);
    });
    writer.end();
}

/// Emits code text, selection whitespace dots, primary + secondary carets, IME preedit, and fold pill.
fn emit_row_code_layer(writer: &mut SlotWriter, context: &RenderContext<'_>, row: &RowEmission<'_>, scratch: &mut visible_lines::RowScratch) {
    decorations::emit_row_indent_guides(writer, context, row.node.child(3), row.indent_guides, row.scroll_col, row.cell_w);
    if !ime_preedit::try_emit_editor_row_preedit(writer, context, ime_preedit::EditorPreeditRow { node: row.node.child(4), text: row.text, spans: row.spans, highlights: row.highlights, local_cursor: row.local_cursor, hl_styles: row.hl_styles }) {
        scratch.sel_ranges.clear();
        scratch.sel_ranges.extend(row.highlights.iter().filter(|h| h.style() == row.hl_styles.selection_bg || h.style() == row.hl_styles.selection_inactive_bg).map(|h| (h.start_byte() as usize, h.end_byte() as usize)));
        let carets = row_chrome::collect_row_caret_highlights_styled(row.text, row.local_cursor, row.slice_start_doc, &context.shell.w6.editor_extra_carets, row_chrome::CaretStyleSet { line: context.editor_font_tier.caret, block: context.styles.shell.editor.caret_block, underline: context.styles.shell.editor.caret_underline }, context.shell.settings.v5.cursor_style.as_str());
        let ws_mode = context.shell.settings.v5.render_whitespace.as_str();
        let all_ws = [(0_usize, row.text.len())];
        let ws_ranges: &[(usize, usize)] = match ws_mode {
            "all" if !row.text.is_empty() => &all_ws,
            "none" => &[],
            _ => &scratch.sel_ranges,
        };
        let has_ws = !ws_ranges.is_empty() && (row.text.contains(' ') || row.text.contains('\t'));
        let disp_owned;
        let (disp_text, disp_spans, base_hl, disp_sel): (&str, &[_], &[_], &[(usize, usize)]) = if has_ws {
            disp_owned = decorations::format_selection_whitespace_dots(row.text, ws_ranges);
            let rm = |b: u32| decorations::remap_byte_for_whitespace_dots(row.text, b as usize, ws_ranges) as u32;
            scratch.spans_owned.clear();
            scratch.spans_owned.extend(row.spans.iter().map(|s| crate::workbench_app::model::SyntaxSpanView { start_byte: rm(s.start_byte), end_byte: rm(s.end_byte), kind: s.kind }));
            scratch.hl_owned.clear();
            scratch.hl_owned.extend(row.highlights.iter().filter_map(|h| TextHighlight::new_checked(rm(h.start_byte()), rm(h.end_byte()), h.style(), h.kind()).ok()));
            scratch.sel_owned.clear();
            scratch.sel_owned.extend(scratch.sel_ranges.iter().map(|&(s, e)| (rm(s as u32) as usize, rm(e as u32) as usize)));
            (&disp_owned, &scratch.spans_owned, &scratch.hl_owned, &scratch.sel_owned)
        } else { (row.text, row.spans, row.highlights, &scratch.sel_ranges) };
        let syntax = context.editor_font_tier.syntax.with_italic_comments(context.shell.settings.v5.italic_comments);
        let hover_local = base_hl.iter().find(|h| h.style() == row.hl_styles.hover_link && h.kind() == kpui::prelude::TextHighlightKind::Underline).map(|h| (h.start_byte() as usize, h.end_byte() as usize));
        let tinted_spans = helpers::with_hover_link_tint(disp_spans, disp_text.len(), hover_local);
        let disp_spans = tinted_spans.as_deref().unwrap_or(disp_spans);
        let emitted_inlay = inlay_hints::try_emit_row_for_context(writer, context, inlay_hints::InlineInlayRow {
            row_node: row.node, line_number: row.line_number, full_line_text: row.full_line_text,
            slice_byte_start: row.slice_byte_start, raw_slice_text: row.text, display_text: disp_text,
            display_spans: disp_spans, base_highlights: base_hl, carets: &carets, selection_ranges: disp_sel,
            syntax: &syntax, hl_styles: row.hl_styles, ws_ranges: has_ws.then_some(ws_ranges),
        });
        if emitted_inlay {
        } else if disp_text.is_empty() {
            writer.text_static(row.node.child(4), syntax.body, "");
            if !carets.is_empty() { writer.text_highlights(&carets); }
        } else if !carets.is_empty() {
            scratch.combined.clear();
            scratch.combined.extend_from_slice(base_hl);
            if has_ws {
                for c in &carets {
                    let s = decorations::remap_byte_for_whitespace_dots(row.text, c.start_byte() as usize, ws_ranges) as u32;
                    let e = decorations::remap_byte_for_whitespace_dots(row.text, c.end_byte() as usize, ws_ranges) as u32;
                    if let Ok(hl) = TextHighlight::new_checked(s, e, c.style(), c.kind()) { scratch.combined.push(hl); }
                }
            } else { scratch.combined.extend_from_slice(&carets); }
            emit_styled_text_with_selection(writer, row.node.child(4), disp_text, disp_spans, &syntax, &scratch.combined, disp_sel);
        } else {
            emit_styled_text_with_selection(writer, row.node.child(4), disp_text, disp_spans, &syntax, base_hl, disp_sel);
        }
    }
    if let Some((true, end_line)) = row.fold_chevron {
        row_chrome::emit_collapsed_pill(writer, row.node.child(12), row.node.child(5), row.line_number, end_line, row.hl_styles.inlay_hint_gap, row.hl_styles.fold_pill, row.hl_styles.fold_pill_text, context.routes.w10.toggle_editor_fold);
    }
    blame_ui::emit_active_line_eol_blame(writer, context, row.node.child(9), row.line_number, row.active);
}
