// @author kongweiguang

//! Center editor card with registry tabs, dirty dot, active caret, minimap, and scrollbar.

mod helpers;
mod tabs;

use kpui::prelude::{IconId, SlotWriter};
use kpui::types::text_span::compute_grapheme_boundaries;

use self::helpers::{
    caret_split_window, clip_line_window_with_bounds, emit_minimap, emit_scrollbar,
    emit_styled_text, wrap_line_window_with_bounds,
};
use self::tabs::{emit_tab, max_tab_label_chars, tab_rail_budget_px};
pub(crate) use self::tabs::{fit_tab_label_chars, hidden_tabs, visible_tab_window};
use super::common::{RenderContext, command_action, icon_button, key, text_button};
use crate::workbench_app::controller::editor_line_budget;
use crate::workbench_app::messages::Command;
use crate::workbench_app::model::EditorLineView;
use crate::workbench_app::shell_state::{ActiveCenterSurface, CenterSurfaceInputs};

/// Emits the flexible center editor island and its independent 34px tab bar.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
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

/// Emits visible lines, empty states, optional minimap strip, and slim vertical scrollbar.
fn emit_code(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/editor/surface");
    writer.begin_container(node, context.styles.shell.editor.surface);
    writer.on_click(command_action(context, Command::FocusEditor));
    let lines_node = node.child(10);
    writer.container(
        lines_node,
        context.styles.shell.editor.lines_col,
        |writer| {
            if context.shell.w6.find_open {
                emit_find_bar(writer, context, lines_node.child(5));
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
                    emitted_rows = emitted_rows
                        .saturating_add(emit_line(writer, context, line, lines_node, remaining));
                }
            }
        },
    );
    if context.view.has_active_document
        && context.view.editor_error.is_none()
        && !context.view.editor_lines.is_empty()
    {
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
    let _reserved_styles = context.styles.shell.editor.selection_bg;
    writer.end();
}

/// Emits the inline `Ctrl+F` find bar above visible editor lines.
fn emit_find_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    find_node: kpui::prelude::NodeKey,
) {
    writer.container(find_node, context.styles.shell.editor.find_bar, |writer| {
        let clipped: String = context.shell.w6.find_query.chars().take(120).collect();
        let query = if context.shell.w6.find_query.is_empty() {
            "查找… (Enter 下一个 · Shift+Enter 上一个 · Esc 关闭)"
        } else {
            clipped.as_str()
        };
        let fg = if context.shell.w6.find_query.is_empty() {
            context.styles.text.dim
        } else {
            context.styles.text.body
        };
        writer.text_styled(find_node.child(1), fg, query);
        if let Some(status) = &context.shell.w6.find_match_status {
            super::common::spacer(writer, context, find_node.child(2));
            writer.text_styled(find_node.child(3), context.styles.text.muted, status);
        }
    });
}

/// Emits one physical line (or bounded wrapped segments) with active-line caret splitting.
fn emit_line(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    line: &EditorLineView,
    parent: kpui::prelude::NodeKey,
    max_rows: usize,
) -> usize {
    let active = line.number == context.view.cursor_line;
    let max_cols = visible_editor_columns(context);
    if context.shell.settings.word_wrap {
        let segments = wrap_line_window_with_bounds(&line.text, &line.spans, max_cols);
        let count = segments.len().min(max_rows.max(1));
        for (seg_idx, segment) in segments.into_iter().take(count).enumerate() {
            let local_cursor = active_caret_offset(line, segment.byte_start, segment.byte_end);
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
                    local_cursor,
                },
            );
        }
        return count;
    }
    let scroll_col = resolve_line_scroll_col(line, context.view.editor_scroll_col, max_cols);
    let (visible_text, visible_spans, local_cursor) = if line.cursor_in_slice.is_some() {
        let (text, spans, byte_start, byte_end) =
            clip_line_window_with_bounds(&line.text, &line.spans, scroll_col, max_cols);
        (text, spans, active_caret_offset(line, byte_start, byte_end))
    } else {
        let (text, spans) = clip_line_window(&line.text, &line.spans, scroll_col, max_cols);
        (text, spans, None)
    };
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
            local_cursor,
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
    local_cursor: Option<usize>,
}

/// Resolves the caret byte offset relative to `[byte_start, byte_end]` when inside that window.
fn active_caret_offset(line: &EditorLineView, byte_start: usize, byte_end: usize) -> Option<usize> {
    let cursor = line.cursor_in_slice?;
    (cursor >= byte_start && cursor <= byte_end).then(|| cursor - byte_start)
}

/// Emits a single 22px editor row with gutter, syntax spans, and optional 2px accent caret bar.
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
            if let Some(cursor_byte) = row.local_cursor {
                let split = caret_split_window(row.text, row.spans, cursor_byte);
                emit_styled_text(
                    writer,
                    row.node.child(4),
                    split.prefix,
                    &split.prefix_spans,
                    &context.editor_font_tier.syntax,
                );
                writer.begin_container(row.node.child(5), context.styles.shell.editor.caret);
                writer.end();
                emit_styled_text(
                    writer,
                    row.node.child(6),
                    split.suffix,
                    &split.suffix_spans,
                    &context.editor_font_tier.syntax,
                );
            } else if row.text.is_empty() {
                writer.text_static(row.node.child(4), context.editor_font_tier.syntax.body, "");
            } else {
                emit_styled_text(
                    writer,
                    row.node.child(4),
                    row.text,
                    row.spans,
                    &context.editor_font_tier.syntax,
                );
            }
        },
    );
    writer.end();
}

/// Estimates visible monospace column capacity from the live logical viewport width.
pub(crate) fn visible_editor_columns(context: &RenderContext<'_>) -> usize {
    let minimap_w = if context.shell.settings.minimap {
        56.0
    } else {
        0.0
    };
    editor_columns_for(
        (context.viewport.width.0 - minimap_w).max(160.0),
        crate::workbench_app::shell_state::SideDockVisibility {
            left: context.left_visible,
            right: context.right_visible,
        },
    )
}

/// Computes visible monospace columns for a given width and effective side-dock flags.
pub(crate) fn editor_columns_for(
    viewport_width: f32,
    docks: crate::workbench_app::shell_state::SideDockVisibility,
) -> usize {
    let left_dock = if docks.left { 270.0 } else { 0.0 };
    let right_dock = if docks.right { 286.0 } else { 0.0 };
    let stripes = 76.0;
    let gutter_and_padding = 56.0 + 22.0 + 18.0;
    let available =
        (viewport_width - stripes - left_dock - right_dock - gutter_and_padding).max(120.0);
    (available / 8.4).floor().max(16.0) as usize
}

/// Computes the horizontal grapheme scroll offset relative to a projected line slice.
pub(crate) fn resolve_line_scroll_col(
    line: &EditorLineView,
    view_scroll_col: usize,
    max_cols: usize,
) -> usize {
    let base = view_scroll_col.saturating_sub(line.slice_start_col);
    if let Some(cursor_byte) = line.cursor_in_slice {
        let bounds = compute_grapheme_boundaries(&line.text);
        let cluster_count = bounds.len().saturating_sub(1);
        if cluster_count == 0 {
            return 0;
        }
        let raw_col = bounds
            .partition_point(|b| *b <= cursor_byte)
            .saturating_sub(1);
        let cursor_col = if cursor_byte >= line.text.len() {
            cluster_count.saturating_sub(1)
        } else {
            raw_col.min(cluster_count.saturating_sub(1))
        };
        let window = max_cols.max(1);
        if cursor_col >= base.saturating_add(window) {
            return cursor_col.saturating_add(1).saturating_sub(window);
        }
        if cursor_col < base {
            return cursor_col;
        }
    }
    base
}

/// Slices a horizontal window `[start_col, start_col + max_cols)` cleanly on grapheme boundaries.
pub(crate) fn clip_line_window<'a>(
    text: &'a str,
    spans: &[crate::workbench_app::model::SyntaxSpanView],
    start_col: usize,
    max_cols: usize,
) -> (&'a str, Vec<crate::workbench_app::model::SyntaxSpanView>) {
    let (clipped, remapped, _, _) = clip_line_window_with_bounds(text, spans, start_col, max_cols);
    (clipped, remapped)
}
