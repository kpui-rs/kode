// @author kongweiguang

//! Center editor card with registry tabs, dirty dot, active caret, minimap, and scrollbar.

mod find_bar;
mod gutter_bars;
mod helpers;
mod highlight_styles;
mod highlights;
pub(crate) mod split;
mod split_bridge;
pub(crate) mod tab_menu;
mod tabs;

#[allow(unused_imports, reason = "Find/Replace overlay hooks")]
pub(crate) use self::find_bar::{FindBarActions, FindBarProps, emit_find_replace_bar};
#[allow(unused_imports, reason = "Git gutter overlay hooks")]
pub(crate) use self::gutter_bars::{
    GitGutterSnapshot, GitLineStatus, GutterBarDescriptor, visible_gutter_bars,
};
#[cfg(test)]
pub(crate) use self::helpers::clip_line_window;
use self::helpers::{
    clip_line_window_with_bounds, emit_minimap, emit_scrollbar, emit_styled_text_with_highlights,
    visible_editor_columns, wrap_line_window_with_bounds,
};
pub(crate) use self::helpers::{editor_columns_for, resolve_line_scroll_col};
pub(crate) use self::highlight_styles::EditorHighlightStyles;
use self::highlights::{HighlightBudget, LineOverlayRanges, compute_slice_highlights};
use self::tabs::{emit_tab, max_tab_label_chars, tab_rail_budget_px};
pub(crate) use self::tabs::{fit_tab_label_chars, hidden_tabs, visible_tab_window};
use super::common::{RenderContext, command_action, icon_button, key, text_button};
use crate::workbench_app::controller::editor_line_budget;
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::EditorLineView;
use crate::workbench_app::shell_state::{ActiveCenterSurface, CenterSurfaceInputs};
use kpui::prelude::{IconId, SlotWriter, TextHighlight};
use kpui::types::text_span::compute_grapheme_boundaries;

/// Emits the flexible center editor island and its independent 34px tab bar.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if let Some(sec) = context.split_secondary
        && context.shell.active_center_surface(CenterSurfaceInputs {
            diff_active: context.view.diff.is_some(),
            has_preview_snapshot: context.view.preview_snapshot.is_some(),
        }) == ActiveCenterSurface::Editor
    {
        split_bridge::emit_from_context(writer, context, sec);
        return;
    }
    writer.container(
        key("kode/editor/card"),
        context.styles.shell.editor.card,
        |writer| {
            emit_tabbar(writer, context);
            let inputs = CenterSurfaceInputs {
                diff_active: context.view.diff.is_some(),
                has_preview_snapshot: context.view.preview_snapshot.is_some(),
            };
            match context.shell.active_center_surface(inputs) {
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
                ActiveCenterSurface::Editor => emit_code(writer, context),
            }
        },
    );
}

/// Emits unique real tabs inside a bounded window centered on the active tab.
fn emit_tabbar(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/editor/tabbar");
    writer.container(node, context.styles.shell.editor.tabbar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.editor.tabs_scroll,
            |writer| {
                let tab_count = context.view.tabs.len().max(1);
                let label_cap = max_tab_label_chars(context.viewport.width.0, tab_count);
                let available = tab_rail_budget_px(context);
                let (range, hidden) = visible_tab_window(&context.view.tabs, available, label_cap);
                let active_rail = if hidden > 0 {
                    (available - 30.0).max(56.0)
                } else {
                    available
                };
                for tab in &context.view.tabs[range] {
                    let per_tab_cap = if tab.active {
                        fit_tab_label_chars(&tab.label, label_cap, active_rail)
                    } else {
                        label_cap
                    };
                    emit_tab(writer, context, tab, node.child(1), per_tab_cap);
                }
                if let Some(diff) = &context.view.diff {
                    tabs::emit_diff_tab(writer, context, diff, node.child(1).child(998_000));
                }
                if hidden > 0 {
                    let badge = format!("+{hidden}");
                    text_button(
                        writer,
                        node.child(1).child(999_999),
                        context.styles.shell.controls.button,
                        &badge,
                        context.styles.text.dim,
                        command_action(context, Command::ToggleTabOverflow),
                    );
                }
            },
        );
        writer.container(
            node.child(2),
            context.styles.shell.editor.tab_actions,
            |writer| {
                if context
                    .view
                    .tabs
                    .iter()
                    .any(|tab| tab.active && tab.markdown)
                {
                    icon_button(
                        writer,
                        node.child(3),
                        context.styles.shell.controls.icon_button,
                        IconId::Preview,
                        context.styles.text.muted,
                        command_action(context, Command::TogglePreview),
                    );
                }
                icon_button(
                    writer,
                    node.child(4),
                    context.styles.shell.controls.icon_button,
                    IconId::Plus,
                    context.styles.text.muted,
                    command_action(context, Command::NewTab),
                );
                icon_button(
                    writer,
                    node.child(5),
                    context.styles.shell.controls.icon_button,
                    IconId::DiffSideBySide,
                    context.styles.text.muted,
                    command_action(context, Command::SplitEditor),
                );
            },
        );
    });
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
}

/// Emits visible lines, empty states, optional minimap strip, and slim vertical scrollbar.
fn emit_code(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let find_state = &context.shell.w6.find_replace;
    let find_props = find_state.open.then(|| FindBarProps {
        query: find_state.query.as_str(),
        replacement: find_state.replacement.as_str(),
        replace_open: find_state.replace_open,
        focus_replace: find_state.focus_replace,
        case_sensitive: find_state.case_sensitive,
        whole_word: find_state.whole_word,
        regex: find_state.regex,
        match_status: find_state.match_status.as_deref(),
        error: find_state.error.as_deref(),
        actions: FindBarActions {
            toggle_case: Some(command_action(context, Command::FindToggleCase)),
            toggle_whole_word: Some(command_action(context, Command::FindToggleWholeWord)),
            toggle_regex: Some(command_action(context, Command::FindToggleRegex)),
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
        highlight_styles: Some(&context.styles.editor_highlights),
        find_bar: find_props.as_ref(),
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
    let lines_node = node.child(10);
    writer.container(
        lines_node,
        context.styles.shell.editor.lines_col,
        |writer| {
            if let Some(find_props) = overlay.find_bar {
                emit_find_replace_bar(writer, context, lines_node.child(5), find_props);
            } else if context.shell.w6.find_open {
                let find_props = FindBarProps::from_wave6_shell(context);
                emit_find_replace_bar(writer, context, lines_node.child(5), &find_props);
            }
            if !context.view.has_active_document {
                writer.text_static(
                    lines_node.child(1),
                    context.styles.text.dim,
                    "打开文件以开始编辑",
                );
            } else if let Some(error) = &context.view.editor_error {
                writer.text_styled(lines_node.child(2), context.styles.text.error, error);
            } else if context.view.editor_lines.is_empty() {
                writer.text_static(lines_node.child(3), context.styles.text.dim, "空文件");
            } else {
                let row_budget = editor_line_budget(
                    context.viewport.height.0,
                    context.drawer,
                    context.diff_toolbar,
                ) as usize;
                let mut emitted_rows = 0_usize;
                for line in &context.view.editor_lines {
                    if row_budget > 0 && emitted_rows >= row_budget {
                        break;
                    }
                    let remaining = if row_budget > 0 {
                        row_budget.saturating_sub(emitted_rows)
                    } else {
                        usize::MAX
                    };
                    let emitted = emit_line(
                        writer,
                        context,
                        line,
                        lines_node,
                        remaining,
                        overlay,
                        hl_styles,
                        &mut hl_budget,
                    );
                    emitted_rows = emitted_rows.saturating_add(emitted);
                }
            }
        },
    );
    emit_editor_chrome_strips(writer, context, node);
    writer.end();
}

/// Emits optional minimap strip and slim vertical scrollbar beside the editor lines column.
fn emit_editor_chrome_strips(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
) {
    if !context.view.has_active_document
        || context.view.editor_error.is_some()
        || context.view.editor_lines.is_empty()
    {
        return;
    }
    if context.shell.settings.minimap {
        emit_minimap(writer, context, node.child(20));
    }
    let visible_lines = editor_line_budget(
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
    ) as usize;
    let first_line = context
        .view
        .editor_lines
        .first()
        .map_or(0, |line| line.number.saturating_sub(1) as usize);
    let total_hint = (context.view.editor_total_lines as usize)
        .max(first_line.saturating_add(context.view.editor_lines.len()));
    if total_hint > visible_lines && visible_lines > 0 {
        emit_scrollbar(
            writer,
            context,
            node.child(30),
            first_line,
            visible_lines,
            total_hint,
        );
    }
}

/// Emits one physical line (or bounded wrapped segments) with active-line caret bar.
#[allow(clippy::too_many_arguments, reason = "Zero-alloc row emission params")]
fn emit_line(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    line: &EditorLineView,
    parent: kpui::prelude::NodeKey,
    max_rows: usize,
    overlay: &EditorOverlayInput<'_>,
    hl_styles: &EditorHighlightStyles,
    hl_budget: &mut HighlightBudget,
) -> usize {
    let active = line.number == context.view.cursor_line;
    let max_cols = visible_editor_columns(context);
    let git_status = overlay.git_gutter.and_then(|snap| {
        snap.status_for_line(overlay.active_doc_rev, overlay.active_repo_gen, line.number)
    });
    let line_overlays = LineOverlayRanges {
        selection: overlay.selection,
        find_matches: overlay.find_matches,
        active_find: overlay.active_find,
        bracket_pair: overlay.bracket_pair,
        diagnostics: &context.view.problems_current,
        active_path: &context.view.active_path,
    };
    if context.shell.settings.word_wrap {
        let segments = wrap_line_window_with_bounds(&line.text, &line.spans, max_cols);
        let count = segments.len().min(max_rows.max(1));
        for (seg_idx, segment) in segments.into_iter().take(count).enumerate() {
            let local_cursor = active_caret_offset(line, segment.byte_start, segment.byte_end);
            let seg_highlights = compute_slice_highlights(
                line,
                segment.text,
                segment.byte_start,
                line_overlays,
                hl_styles,
                hl_budget.remaining(),
            );
            hl_budget.consume(seg_highlights.len());
            let row_node = parent.child(100 + line.number).child(seg_idx as u64);
            emit_visual_row(
                writer,
                context,
                RowEmission {
                    node: row_node,
                    line_number: line.number,
                    active,
                    show_number: seg_idx == 0,
                    text: segment.text,
                    spans: &segment.spans,
                    highlights: &seg_highlights,
                    local_cursor,
                    git_status: (seg_idx == 0).then_some(git_status).flatten(),
                    hl_styles,
                },
            );
        }
        return count;
    }
    let scroll_col = resolve_line_scroll_col(line, context.view.editor_scroll_col, max_cols);
    let (visible_text, visible_spans, byte_start, byte_end) =
        clip_line_window_with_bounds(&line.text, &line.spans, scroll_col, max_cols);
    let local_cursor = active_caret_offset(line, byte_start, byte_end);
    let row_highlights = compute_slice_highlights(
        line,
        visible_text,
        byte_start,
        line_overlays,
        hl_styles,
        hl_budget.remaining(),
    );
    hl_budget.consume(row_highlights.len());
    emit_visual_row(
        writer,
        context,
        RowEmission {
            node: parent.child(100 + line.number),
            line_number: line.number,
            active,
            show_number: true,
            text: visible_text,
            spans: &visible_spans,
            highlights: &row_highlights,
            local_cursor,
            git_status,
            hl_styles,
        },
    );
    1
}

/// Parameters describing one emitted visual editor row.
struct RowEmission<'a> {
    node: kpui::prelude::NodeKey,
    line_number: u64,
    active: bool,
    show_number: bool,
    text: &'a str,
    spans: &'a [crate::workbench_app::model::SyntaxSpanView],
    highlights: &'a [TextHighlight],
    local_cursor: Option<usize>,
    git_status: Option<GitLineStatus>,
    hl_styles: &'a EditorHighlightStyles,
}

/// Resolves the caret byte offset relative to `[byte_start, byte_end]` when inside that window.
fn active_caret_offset(line: &EditorLineView, byte_start: usize, byte_end: usize) -> Option<usize> {
    let cursor = line.cursor_in_slice?;
    (cursor >= byte_start && cursor <= byte_end).then(|| cursor - byte_start)
}

/// Emits a single 22px editor row with gutter, Git bar, syntax spans, highlights, and caret bar.
fn emit_visual_row(writer: &mut SlotWriter, context: &RenderContext<'_>, row: RowEmission<'_>) {
    let row_style = if row.active {
        context.styles.shell.editor.row_active
    } else {
        context.styles.shell.editor.row
    };
    writer.begin_container(row.node, row_style);
    writer.container(
        row.node.child(1),
        context.styles.shell.editor.gutter,
        |writer| {
            if let Some(status) = row.git_status {
                gutter_bars::emit_gutter_bar(writer, row.node.child(7), status, row.hl_styles);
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
        },
    );
    writer.container(
        row.node.child(3),
        context.styles.shell.editor.code_layer,
        |writer| {
            let caret_hl = row.local_cursor.map(|cursor_byte| {
                let snapped = snap_caret_byte(row.text, cursor_byte);
                TextHighlight::caret(snapped as u32, context.styles.shell.editor.caret)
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

/// Snaps a slice-local byte offset down to a valid UTF-8 grapheme boundary for `TextHighlight::caret`.
fn snap_caret_byte(text: &str, cursor_byte: usize) -> usize {
    if text.is_empty() || cursor_byte == 0 {
        return 0;
    }
    let bounds = compute_grapheme_boundaries(text);
    let idx = bounds.partition_point(|&b| b <= cursor_byte.min(text.len()));
    if idx == 0 { 0 } else { bounds[idx - 1] }
}
