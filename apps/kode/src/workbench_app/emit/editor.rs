// @author kongweiguang

//! Center editor card with registry tabs, dirty dot, active caret, minimap, and scrollbar.

pub(crate) mod blame_ui;
pub(crate) mod decorations;
mod find_bar;
pub(crate) mod find_card;
pub(crate) mod folding_minimap;
mod gutter_bars;
pub(crate) mod gutter_diff;
pub(crate) mod gutter_diff_popup;
pub(crate) mod guides;
mod helpers;
mod highlight_styles;
mod highlights;
pub(crate) mod ime_preedit;
mod row_chrome;
pub(crate) mod split;
mod split_bridge;
pub(crate) mod sticky_scroll;
pub(crate) mod tab_menu;
pub(crate) mod tabs;
pub(crate) mod welcome_page;
pub(crate) mod word_highlight;
#[cfg(test)]
mod tests_p7w1_hotfix;
#[cfg(test)]
mod tests_wp_h10a;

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
pub(crate) use self::helpers::{editor_columns_for, resolve_line_scroll_col};
pub(crate) use self::highlight_styles::EditorHighlightStyles;
use self::highlights::{HighlightBudget, LineOverlayRanges, compute_slice_highlights};
use self::row_chrome::{build_doc_folds, emit_editor_chrome_strips};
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
                            let stored = context
                                .shell
                                .w6
                                .tabs_ui
                                .preview_mode_for(tab.view_id.raw(), &tab.path)
                                .unwrap_or(crate::workbench_app::tabs_state::PreviewMode::Split);
                            let eff = stored.effective_for_width(context.viewport.width.0 - 300.0);
                            (eff == crate::workbench_app::tabs_state::PreviewMode::Split)
                                .then_some(context.view.preview_snapshot.as_ref())
                                .flatten()
                        });
                    if let Some(snapshot) = md_split {
                        let split_half_w = ((helpers::compute_editor_surface_width(context) - 4.0) * 0.5).max(160.0);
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
    pub(crate) find_bar: Option<&'a FindBarProps<'a>>,
    pub(crate) split_width_px: Option<f32>,
}

/// Emits code surface constrained to `split_width_px` when rendered inside Markdown Split.
fn emit_code_with_width(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    split_width_px: Option<f32>,
) {
    let find_state = &context.shell.w6.find_replace;
    let find_props = find_state.open.then(|| FindBarProps {
        query: find_state.query.as_str(), replacement: find_state.replacement.as_str(),
        replace_open: find_state.replace_open, focus_replace: find_state.focus_replace,
        case_sensitive: find_state.case_sensitive, whole_word: find_state.whole_word,
        regex: find_state.regex, in_selection: find_state.in_selection,
        match_status: find_state.match_status.as_deref(), error: find_state.error.as_deref(),
        actions: FindBarActions {
            focus_query: Some(command_action(context, Command::FindFocusQuery)),
            toggle_case: Some(command_action(context, Command::FindToggleCase)),
            toggle_whole_word: Some(command_action(context, Command::FindToggleWholeWord)),
            toggle_regex: Some(command_action(context, Command::FindToggleRegex)),
            toggle_in_selection: Some(command_action(context, Command::FindToggleInSelection)),
            prev_match: Some(command_action(context, Command::FindPrev)),
            next_match: Some(command_action(context, Command::FindNext)),
            replace_one: Some(command_action(context, Command::FindReplaceOne)),
            replace_all: Some(command_action(context, Command::FindReplaceAll)),
            close: Some(command_action(context, Command::FindClose)),
        },
    });
    let overlay = EditorOverlayInput {
        selection: context.editor_selection,
        find_matches: context.editor_find_matches,
        active_find: context.editor_active_find,
        bracket_pair: context.editor_bracket_pair,
        git_gutter: gutter_diff::active_git_gutter(context),
        highlight_styles: Some(&context.styles.editor_highlights),
        find_bar: find_props.as_ref(),
        split_width_px,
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
    let doc_name = editor_document_name(context);
    writer.a11y(SemanticRole::Document, &doc_name);
    if context.view.has_active_document && context.view.editor_error.is_none() {
        let preview = collect_editor_a11y_value(&context.view.editor_lines);
        if !preview.is_empty() {
            writer.a11y_value(&preview);
        }
    }
    let cell_w = crate::workbench_app::font_metrics::mono_cell_width_px(f32::from(context.shell.settings.font_size.max(8)));
    let lines_node = node.child(10);
    writer.container(
        lines_node,
        context.styles.shell.editor.lines_col,
        |writer| {
            sticky_scroll::emit_sticky_headers(writer, context, lines_node, &context.view.sticky_headers);
            if !context.view.has_active_document {
                let hint = crate::workbench_app::i18n::tr("editor-empty-hint");
                writer.text_styled(lines_node.child(1), context.styles.text.dim, &hint);
            } else if let Some(error) = &context.view.editor_error {
                writer.text_styled(lines_node.child(2), context.styles.text.error, error);
            } else if context.view.editor_lines.is_empty() {
                let empty = crate::workbench_app::i18n::tr("editor-empty-file");
                writer.text_styled(lines_node.child(3), context.styles.text.dim, &empty);
            } else {
                let row_budget = editor_row_budget(context);
                let (ranges, folds) = build_doc_folds(context);
                let vis_texts: Vec<&str> = context.view.editor_lines.iter().filter(|l| !folds.is_line_hidden(l.number as usize)).map(|l| l.text.as_str()).collect();
                let cursor_vis_idx = context.view.editor_lines.iter().filter(|l| !folds.is_line_hidden(l.number as usize)).position(|l| l.number == context.view.cursor_line).unwrap_or(0);
                let guides = folding_minimap::compute_indent_guides(&vis_texts, cursor_vis_idx, usize::from(context.tab_spaces.max(1)));
                let (mut emitted_rows, mut vis_idx) = (0_usize, 0_usize);
                for line in &context.view.editor_lines {
                    let doc_line = line.number as usize;
                    if folds.is_line_hidden(doc_line) { continue; }
                    if row_budget > 0 && emitted_rows >= row_budget { break; }
                    let remaining = if row_budget > 0 { row_budget.saturating_sub(emitted_rows) } else { usize::MAX };
                    let chevron = folds.chevron_range_for(doc_line, &ranges);
                    let row_guides = guides.get(vis_idx).map_or(&[][..], Vec::as_slice);
                    let emitted = emit_line(writer, context, line, lines_node, remaining, overlay, hl_styles, &mut hl_budget, chevron, row_guides, cell_w);
                    emitted_rows = emitted_rows.saturating_add(emitted);
                    vis_idx += 1;
                }
            }
        },
    );
    let surface_h = (context.view.pane_heights.editor_visible_lines_with_row_height(context.viewport.height.0, context.drawer, context.diff_toolbar, context.editor_font_tier.row_height_px) as f32 * context.editor_font_tier.row_height_px.max(12.0)).max(0.0);
    decorations::emit_column_ruler(writer, context, node, surface_h, context.view.editor_scroll_col, cell_w);
    emit_editor_chrome_strips(writer, context, node);
    emit_editor_overlays_after_strips(writer, context, node, overlay);
    writer.end();
}

/// Returns remaining scrollable line budget after reserving pinned sticky headers.
fn editor_row_budget(context: &RenderContext<'_>) -> usize {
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

/// Emits active gutter diff popover and floating Find card strictly after chrome strips.
fn emit_editor_overlays_after_strips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    overlay: &EditorOverlayInput<'_>,
) {
    gutter_diff::emit_gutter_diff_popup_if_open(writer, context, node.child(90), overlay.git_gutter);
    // Hide the floating Find card while a top-level modal owns focus so its chips never
    // compete visually or interactively with Quick Open / Settings (`#1012`).
    if context.shell.w6.quick_open.open || context.shell.settings_open {
        return;
    }
    if let Some(find_props) = overlay.find_bar {
        find_card::emit_find_card_live(writer, context, find_props, overlay.split_width_px);
    } else if context.shell.w6.find_open {
        let find_props = FindBarProps::from_wave6_shell(context);
        find_card::emit_find_card_live(writer, context, &find_props, overlay.split_width_px);
    }
}

/// Emits one physical line (or bounded wrapped segments) with active-line caret bar.
#[allow(clippy::too_many_arguments, reason = "Zero-alloc row emission params")]
fn emit_line(
    writer: &mut SlotWriter, context: &RenderContext<'_>, line: &EditorLineView,
    parent: kpui::prelude::NodeKey, max_rows: usize, overlay: &EditorOverlayInput<'_>,
    hl_styles: &EditorHighlightStyles, hl_budget: &mut HighlightBudget,
    fold_chevron: Option<(bool, usize)>, indent_guides: &[folding_minimap::IndentGuide], cell_w: f32,
) -> usize {
    let active = line.number == context.view.cursor_line;
    let max_cols = overlay.split_width_px.map_or_else(|| visible_editor_columns(context), helpers::visible_editor_columns_for_surface_width);
    let git_status = overlay.git_gutter.and_then(|snap| snap.status_for_line(overlay.active_doc_rev, overlay.active_repo_gen, line.number));
    let word_occurrence = word_highlight::resolve_caret_word_for_emission(context, overlay.selection);
    let line_overlays = LineOverlayRanges {
        selection: overlay.selection,
        extra_selections: &context.shell.w6.editor_extra_selections,
        selection_focused: context.shell.window_focused,
        word_occurrence: word_occurrence.as_deref(),
        find_matches: overlay.find_matches,
        active_find: overlay.active_find,
        bracket_pair: overlay.bracket_pair, hover_link: context.lsp_bridge.and_then(|b| b.pointer_hover()).map(|h| (h.start, h.end)),
        diagnostics: &context.view.problems_current,
        active_path: &context.view.active_path,
    };
    if context.shell.settings.word_wrap {
        let segments = wrap_line_window_with_bounds(&line.text, &line.spans, max_cols);
        let count = segments.len().min(max_rows.max(1));
        for (seg_idx, segment) in segments.into_iter().take(count).enumerate() {
            let local_cursor = active_caret_offset(line, segment.byte_start, segment.byte_end);
            let seg_highlights = compute_slice_highlights(line, segment.text, segment.byte_start, line_overlays, hl_styles, hl_budget.remaining());
            hl_budget.consume(seg_highlights.len());
            let row_node = kode_editor::visual_row_node_key(parent, line.number, seg_idx.min(u16::MAX as usize) as u16);
            emit_visual_row(writer, context, RowEmission {
                node: row_node, line_number: line.number, active, show_number: seg_idx == 0,
                text: segment.text, slice_start_doc: line.slice_start_byte.saturating_add(segment.byte_start as u64),
                spans: &segment.spans, highlights: &seg_highlights, local_cursor,
                git_status: (seg_idx == 0).then_some(git_status).flatten(), hl_styles,
                fold_chevron: (seg_idx == 0).then_some(fold_chevron).flatten(),
                indent_guides: if seg_idx == 0 { indent_guides } else { &[] }, scroll_col: 0, cell_w,
            });
        }
        return count;
    }
    let scroll_col = resolve_line_scroll_col(line, context.view.editor_scroll_col, max_cols);
    let (visible_text, visible_spans, byte_start, byte_end) = clip_line_window_with_bounds(&line.text, &line.spans, scroll_col, max_cols);
    let local_cursor = active_caret_offset(line, byte_start, byte_end);
    let row_highlights = compute_slice_highlights(line, visible_text, byte_start, line_overlays, hl_styles, hl_budget.remaining());
    hl_budget.consume(row_highlights.len());
    emit_visual_row(writer, context, RowEmission {
        node: kode_editor::visual_row_node_key(parent, line.number, 0), line_number: line.number, active,
        show_number: true, text: visible_text, slice_start_doc: line.slice_start_byte.saturating_add(byte_start as u64),
        spans: &visible_spans, highlights: &row_highlights, local_cursor, git_status, hl_styles, fold_chevron,
        indent_guides, scroll_col, cell_w,
    });
    1
}

/// Parameters describing one emitted visual editor row.
struct RowEmission<'a> {
    node: kpui::prelude::NodeKey,
    line_number: u64,
    active: bool,
    show_number: bool,
    text: &'a str,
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
}

/// Resolves the caret byte offset relative to `[byte_start, byte_end]` when inside that window.
fn active_caret_offset(line: &EditorLineView, byte_start: usize, byte_end: usize) -> Option<usize> {
    let cursor = line.cursor_in_slice?;
    (cursor >= byte_start && cursor <= byte_end).then(|| cursor - byte_start)
}

/// Emits a single 22px editor row with gutter, Git bar, syntax spans, highlights, and caret bar.
fn emit_visual_row(writer: &mut SlotWriter, context: &RenderContext<'_>, row: RowEmission<'_>) {
    let row_style = if row.active {
        context.editor_font_tier.row_active
    } else {
        context.editor_font_tier.row
    };
    writer.begin_container(row.node, row_style);
    writer.container(
        row.node.child(1),
        context.editor_font_tier.gutter,
        |writer| {
            if let Some(status) = row.git_status {
                let act = gutter_diff::gutter_bar_click_action(context, row.line_number);
                gutter_bars::emit_gutter_bar_clickable(writer, row.node.child(7), status, row.hl_styles, act);
            }
            if row.show_number && context.shell.settings.line_numbers {
                let number = row.line_number.to_string();
                let style = if row.active {
                    context.editor_font_tier.gutter_active
                } else {
                    context.editor_font_tier.gutter_dim
                };
                writer.text_styled(row.node.child(2), style, &number);
            }
            if let Some((collapsed, end_line)) = row.fold_chevron {
                row_chrome::emit_fold_chevron_svg(
                    writer,
                    row.node.child(8),
                    row_chrome::FoldChevronArgs {
                        line_number: row.line_number,
                        collapsed,
                        end_line,
                        fold_slot_style: context.editor_font_tier.fold_slot,
                        icon_style: context.editor_font_tier.gutter_dim,
                        toggle_route: context.routes.w10.toggle_editor_fold,
                    },
                );
            } else {
                // Reserve fixed chevron slot width so line numbers align vertically to the pixel.
                writer.begin_container(row.node.child(8), context.editor_font_tier.fold_slot);
                writer.end();
            }
        },
    );
    writer.container(row.node.child(3), context.editor_font_tier.code_layer, |writer| {
        emit_row_code_layer(writer, context, &row);
    });
    writer.end();
}

/// Emits code text, selection whitespace dots, primary + secondary carets, IME preedit, and fold pill.
fn emit_row_code_layer(writer: &mut SlotWriter, context: &RenderContext<'_>, row: &RowEmission<'_>) {
    decorations::emit_row_indent_guides(writer, context, row.node.child(3), row.indent_guides, row.scroll_col, row.cell_w);
    if !ime_preedit::try_emit_editor_row_preedit(writer, context, ime_preedit::EditorPreeditRow { node: row.node.child(4), text: row.text, spans: row.spans, highlights: row.highlights, local_cursor: row.local_cursor, hl_styles: row.hl_styles }) {
        let sel_ranges: Vec<(usize, usize)> = row.highlights.iter().filter(|h| h.style() == row.hl_styles.selection_bg || h.style() == row.hl_styles.selection_inactive_bg).map(|h| (h.start_byte() as usize, h.end_byte() as usize)).collect();
        let carets = row_chrome::collect_row_caret_highlights_styled(row.text, row.local_cursor, row.slice_start_doc, &context.shell.w6.editor_extra_carets, row_chrome::CaretStyleSet { line: context.editor_font_tier.caret, block: context.styles.shell.editor.caret_block, underline: context.styles.shell.editor.caret_underline }, context.shell.settings.v5.cursor_style.as_str());
        let ws_mode = context.shell.settings.v5.render_whitespace.as_str();
        let all_ws = [(0_usize, row.text.len())];
        let ws_ranges: &[(usize, usize)] = match ws_mode {
            "all" if !row.text.is_empty() => &all_ws,
            "none" => &[],
            _ => &sel_ranges,
        };
        let has_ws = !ws_ranges.is_empty() && (row.text.contains(' ') || row.text.contains('\t'));
        let (disp_owned, spans_owned, hl_owned, sel_owned);
        let (disp_text, disp_spans, base_hl, disp_sel): (&str, &[_], &[_], &[(usize, usize)]) = if has_ws {
            disp_owned = decorations::format_selection_whitespace_dots(row.text, ws_ranges);
            let rm = |b: u32| decorations::remap_byte_for_whitespace_dots(row.text, b as usize, ws_ranges) as u32;
            spans_owned = row.spans.iter().map(|s| crate::workbench_app::model::SyntaxSpanView { start_byte: rm(s.start_byte), end_byte: rm(s.end_byte), kind: s.kind }).collect::<Vec<_>>();
            hl_owned = row.highlights.iter().filter_map(|h| TextHighlight::new_checked(rm(h.start_byte()), rm(h.end_byte()), h.style(), h.kind()).ok()).collect::<Vec<_>>();
            sel_owned = sel_ranges.iter().map(|&(s, e)| (rm(s as u32) as usize, rm(e as u32) as usize)).collect::<Vec<_>>();
            (&disp_owned, &spans_owned, &hl_owned, &sel_owned)
        } else { (row.text, row.spans, row.highlights, &sel_ranges) };
        let syntax = context
            .editor_font_tier
            .syntax
            .with_italic_comments(context.shell.settings.v5.italic_comments);
        if disp_text.is_empty() {
            writer.text_static(row.node.child(4), syntax.body, "");
            if !carets.is_empty() { writer.text_highlights(&carets); }
        } else if !carets.is_empty() {
            let mut combined = Vec::with_capacity(base_hl.len() + carets.len());
            combined.extend_from_slice(base_hl);
            if has_ws {
                for c in &carets {
                    let s = decorations::remap_byte_for_whitespace_dots(row.text, c.start_byte() as usize, ws_ranges) as u32;
                    let e = decorations::remap_byte_for_whitespace_dots(row.text, c.end_byte() as usize, ws_ranges) as u32;
                    if let Ok(hl) = TextHighlight::new_checked(s, e, c.style(), c.kind()) {
                        combined.push(hl);
                    }
                }
            } else { combined.extend_from_slice(&carets); }
            emit_styled_text_with_selection(writer, row.node.child(4), disp_text, disp_spans, &syntax, &combined, disp_sel);
        } else {
            emit_styled_text_with_selection(writer, row.node.child(4), disp_text, disp_spans, &syntax, base_hl, disp_sel);
        }
    }
    if let Some((true, end_line)) = row.fold_chevron {
        row_chrome::emit_collapsed_pill(
            writer, row.node.child(5), row.line_number, end_line,
            context.styles.shell.editor.selection_bg, context.styles.text.dim, context.routes.w10.toggle_editor_fold,
        );
    }
    row_chrome::emit_inline_inlay_hints(writer, context, row.node.child(6), row.line_number);
    blame_ui::emit_active_line_eol_blame(writer, context, row.node.child(9), row.line_number, row.active);
}

/// Returns the active document title for UIA `Document` naming without concatenating code text.
fn editor_document_name(context: &RenderContext<'_>) -> String {
    context
        .view
        .tabs
        .iter()
        .find(|tab| tab.active)
        .map(|tab| tab.label.clone())
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| crate::workbench_app::i18n::tr("editor-a11y-pane"))
}

/// Joins visible editor lines into a bounded UTF-8 snapshot for UIA `Value`/`Text` patterns.
fn collect_editor_a11y_value(lines: &[EditorLineView]) -> String {
    const MAX_EDITOR_A11Y_BYTES: usize = 16 * 1024;
    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        let sep = usize::from(idx > 0);
        if out.len() + sep + line.text.len() > MAX_EDITOR_A11Y_BYTES {
            break;
        }
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&line.text);
    }
    out
}
