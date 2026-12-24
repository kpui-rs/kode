// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive terminal dock body with session tab chips, bounded grid rows, and block cursor.

use kpui::prelude::{
    BoundAction, NodeKey, Route, SlotWriter, TextPaintSpan, validate_text_paint_spans,
};
use kpui::types::text_span::compute_grapheme_boundaries;

use super::super::common::{RenderContext, key, text_button};
use crate::workbench_app::terminal::{TerminalScreenView, TerminalTabView};

/// Hard ceiling on terminal grid rows emitted per frame to bound shaping and layout cost.
pub(crate) const MAX_TERMINAL_VISIBLE_ROWS: usize = 48;

/// Full-block glyph rendered when the active cursor sits at or beyond the end of a trimmed row.
const BLOCK_CURSOR_GLYPH: char = '\u{2588}';

/// Emits the interactive terminal pane: session tabs, monospace grid rows, cursor, and status copy.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    focused: bool,
    focus_action: BoundAction,
    switch_session_route: Option<Route<u64>>,
) {
    let node = key("kode/terminal/root");
    writer.begin_container(node, context.styles.shell.dock.body);
    writer.on_click(focus_action);

    if !screen.sessions.is_empty() {
        emit_session_tabs(
            writer,
            context,
            &screen.sessions,
            switch_session_route,
            node.child(1),
        );
    }

    emit_grid_body(writer, context, screen, focused, node.child(2));
    emit_status_bar(writer, context, screen, focused, node.child(3));
    writer.end();
}

/// Emits clickable session tab chips (`pwsh 1`, `cmd 2`, ...) inside a compact 30px bar.
fn emit_session_tabs(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    sessions: &[TerminalTabView],
    switch_session_route: Option<Route<u64>>,
    node: NodeKey,
) {
    writer.container(node, context.styles.shell.dock.commit_bar, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.frame.topbar_group,
            |writer| {
                let cap = terminal_tab_capacity(context);
                let (tab_window, start_idx) = visible_terminal_tabs(sessions, cap);
                if start_idx > 0
                    && let Some(route) = switch_session_route
                {
                    let prev = &sessions[start_idx - 1];
                    text_button(
                        writer,
                        node.child(90),
                        context.styles.shell.controls.button,
                        "‹",
                        context.styles.text.muted,
                        route.bind(prev.id.raw()),
                    );
                }
                for tab in tab_window {
                    let chip_node = node.child(100 + tab.id.raw());
                    let style = context
                        .styles
                        .shell
                        .controls
                        .button_for(&tab.label, tab.active);
                    let fg = if tab.active {
                        context.styles.text.white
                    } else {
                        context.styles.text.muted
                    };
                    if let Some(route) = switch_session_route {
                        text_button(
                            writer,
                            chip_node,
                            style,
                            &tab.label,
                            fg,
                            route.bind(tab.id.raw()),
                        );
                    } else {
                        writer.container(chip_node, style, |writer| {
                            writer.text_styled(chip_node.child(1), fg, &tab.label);
                        });
                    }
                }
                let end_idx = start_idx + tab_window.len();
                if end_idx < sessions.len()
                    && let Some(route) = switch_session_route
                {
                    let next = &sessions[end_idx];
                    text_button(
                        writer,
                        node.child(91),
                        context.styles.shell.controls.button,
                        "›",
                        context.styles.text.muted,
                        route.bind(next.id.raw()),
                    );
                }
            },
        );
    });
}

/// Computes how many session pills fit inside the live rail width after reserving `‹` and `›`.
fn terminal_tab_capacity(context: &RenderContext<'_>) -> usize {
    let left_dock = if context.left_visible
        && context.drawer != crate::workbench_app::shell_state::DrawerMode::FullBody
    {
        270.0
    } else {
        0.0
    };
    let right_dock = if context.right_visible
        && context.drawer != crate::workbench_app::shell_state::DrawerMode::FullBody
    {
        286.0
    } else {
        0.0
    };
    let available = (context.viewport.width.0 - 76.0 - left_dock - right_dock - 72.0).max(88.0);
    (available / 88.0).floor().clamp(1.0, 12.0) as usize
}

/// Returns a bounded tab slice centered on the active session plus its starting index.
fn visible_terminal_tabs(sessions: &[TerminalTabView], cap: usize) -> (&[TerminalTabView], usize) {
    if sessions.len() <= cap || cap == 0 {
        return (sessions, 0);
    }
    let active = sessions.iter().position(|t| t.active).unwrap_or(0);
    let start = active
        .saturating_add(1)
        .saturating_sub(cap)
        .min(sessions.len().saturating_sub(cap));
    (&sessions[start..start + cap], start)
}

/// Emits either lifecycle empty guidance or bounded monospace rows with a visible block cursor.
fn emit_grid_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    focused: bool,
    node: NodeKey,
) {
    writer.container(node, context.styles.shell.editor.lines_col, |writer| {
        let all_blank = screen.lines.iter().all(|line| line.is_empty());
        if screen.is_starting && all_blank {
            writer.text_static(node.child(1), context.styles.text.muted, "正在启动终端…");
            return;
        }
        if let Some(reason) = screen.failure_reason.as_deref()
            && !screen.has_live_session
        {
            let msg = format!("终端启动失败：{reason}");
            writer.text_styled(node.child(2), context.styles.text.error, &msg);
            writer.text_static(node.child(3), context.styles.text.dim, "点击此处输入命令");
            return;
        }
        if screen.is_exited && !screen.has_live_session {
            writer.text_static(node.child(4), context.styles.text.muted, "终端已退出");
            writer.text_static(node.child(5), context.styles.text.dim, "点击此处输入命令");
            return;
        }
        if screen.lines.is_empty() {
            let msg = if crate::workbench_app::controller::terminal_visible_rows(
                context.viewport.height.0,
                context.drawer,
                context.diff_toolbar,
            ) == 0
            {
                "高度不足"
            } else {
                "点击此处输入命令"
            };
            writer.text_static(node.child(6), context.styles.text.dim, msg);
            return;
        }

        let visible = screen.lines.len().min(MAX_TERMINAL_VISIBLE_ROWS);
        for (row_idx, line) in screen.lines.iter().take(visible).enumerate() {
            let row_node = node.child(100 + row_idx as u64);
            let cursor_col = screen
                .cursor
                .and_then(|(c_row, c_col)| (c_row == row_idx).then_some(c_col));
            emit_terminal_row(writer, context, line, cursor_col, focused, row_node);
        }
    });
}

/// Emits one fixed-height 22px monospace terminal row, highlighting the cursor cell when present.
fn emit_terminal_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    line: &str,
    cursor_col: Option<usize>,
    focused: bool,
    node: NodeKey,
) {
    writer.container(node, context.styles.shell.editor.row, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.editor.code_layer,
            |writer| {
                if let Some(col) = cursor_col {
                    let (rendered, (start, end)) = format_line_with_cursor(line, col);
                    let cursor_style = if focused {
                        context.styles.text.accent
                    } else {
                        context.styles.text.dim
                    };
                    let start_u32 = u32::try_from(start).unwrap_or(0);
                    let end_u32 = u32::try_from(end).unwrap_or(0);
                    let spans = [TextPaintSpan::new(start_u32, end_u32, cursor_style)];
                    let boundaries = compute_grapheme_boundaries(&rendered);
                    if start < end
                        && validate_text_paint_spans(&rendered, &spans, &boundaries).is_ok()
                    {
                        writer.text_spans(
                            node.child(2),
                            &rendered,
                            &spans,
                            context.styles.syntax.body,
                        );
                    } else {
                        writer.text_styled(node.child(2), context.styles.syntax.body, &rendered);
                    }
                } else if line.is_empty() {
                    writer.text_static(node.child(2), context.styles.syntax.body, "");
                } else {
                    writer.text_styled(node.child(2), context.styles.syntax.body, line);
                }
            },
        );
    });
}

/// Emits a compact bottom hint row showing focus guidance or live session status.
fn emit_status_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    focused: bool,
    node: NodeKey,
) {
    writer.container(node, context.styles.shell.dock.commit_bar, |writer| {
        let hint = if screen.is_starting {
            "正在启动终端…"
        } else if screen.is_exited && !screen.has_live_session {
            "终端已退出"
        } else if !focused {
            "点击此处输入命令"
        } else if screen.has_live_session {
            "终端已聚焦"
        } else {
            "点击此处输入命令"
        };
        writer.text_static(node.child(1), context.styles.text.status, hint);
        writer.begin_container(node.child(2), context.styles.shell.frame.spacer);
        writer.end();
        writer.text_styled(node.child(3), context.styles.text.dim, &screen.status_label);
    });
}

/// Formats one row with a visible cursor span at terminal cell column `cursor_col`.
///
/// Highlights existing grapheme clusters in place (preserving CJK and combining-mark alignment)
/// and appends space padding plus a full-block cursor glyph (U+2588) when `cursor_col` sits at
/// or past the trimmed line end.
fn format_line_with_cursor(line: &str, cursor_col: usize) -> (String, (usize, usize)) {
    let boundaries = compute_grapheme_boundaries(line);
    let mut out = String::with_capacity(line.len().saturating_add(4));
    let mut col = 0_usize;
    let mut cursor_range = None;

    for pair in boundaries.windows(2) {
        let cluster = &line[pair[0]..pair[1]];
        let width = cluster_cell_width(cluster);
        let start = out.len();
        out.push_str(cluster);
        let end = out.len();
        if cursor_range.is_none() && col <= cursor_col && cursor_col < col.saturating_add(width) {
            cursor_range = Some((start, end));
        }
        col = col.saturating_add(width);
    }

    if cursor_range.is_none() {
        while col < cursor_col {
            out.push(' ');
            col = col.saturating_add(1);
        }
        let start = out.len();
        out.push(BLOCK_CURSOR_GLYPH);
        let end = out.len();
        cursor_range = Some((start, end));
    }

    (out, cursor_range.unwrap_or((0, 0)))
}

/// Computes the cell display width of one Unicode grapheme cluster.
fn cluster_cell_width(cluster: &str) -> usize {
    cluster.chars().map(char_cell_width).max().unwrap_or(0)
}

/// Computes the terminal cell display width matching `kode_terminal::grid::cells`.
fn char_cell_width(value: char) -> usize {
    let code = value as u32;
    if matches!(
        code,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE20..=0xFE2F
            | 0xFE00..=0xFE0F
            | 0xE0100..=0xE01EF
            | 0x1F3FB..=0x1F3FF
            | 0xE0020..=0xE007F
    ) || value == '\u{200d}'
    {
        return 0;
    }
    if code <= 0x7F {
        return 1;
    }
    if matches!(
        code,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    ) {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_formats_eol_midline_and_cjk_wide_columns() {
        let (eol, range) = format_line_with_cursor("pwsh>", 5);
        assert_eq!(&eol[range.0..range.1], "\u{2588}");
        assert_eq!(eol, "pwsh>\u{2588}");

        let (mid, mid_range) = format_line_with_cursor("echo hi", 5);
        assert_eq!(mid, "echo hi");
        assert_eq!(&mid[mid_range.0..mid_range.1], "h");

        let (cjk, cjk_range) = format_line_with_cursor("\u{4F60}\u{597D}a", 2);
        assert_eq!(cjk, "\u{4F60}\u{597D}a");
        assert_eq!(&cjk[cjk_range.0..cjk_range.1], "\u{597D}");

        let (padded, pad_range) = format_line_with_cursor("hi", 5);
        assert_eq!(padded, "hi   \u{2588}");
        assert_eq!(&padded[pad_range.0..pad_range.1], "\u{2588}");

        let (combining, comb_range) = format_line_with_cursor("e\u{0301}x", 0);
        assert_eq!(combining, "e\u{0301}x");
        assert_eq!(&combining[comb_range.0..comb_range.1], "e\u{0301}");
    }
}
