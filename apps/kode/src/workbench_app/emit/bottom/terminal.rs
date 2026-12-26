// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive terminal dock body with session tab chips, ANSI runs, selection, and block cursor.

mod projection;

use kpui::prelude::{
    BoundAction, NodeKey, Route, SemanticRole, SlotWriter, StyleId, TextHighlight, TextPaintSpan,
};

use self::projection::{format_line_with_cursor, project_row_decorations};
use super::super::common::{RenderContext, key, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::terminal::{
    AnsiPalette, AnsiStyleRun, TerminalScreenView, TerminalSelection, TerminalTabView,
};
use kode_core::i18n::ArgValue;

/// Hard ceiling on terminal grid rows emitted per frame to bound shaping and layout cost.
pub(crate) const MAX_TERMINAL_VISIBLE_ROWS: usize = 48;

/// Optional ANSI palette, selection overlay, and secondary-click context-menu bindings.
#[derive(Debug, Default)]
pub(crate) struct TerminalEmitExtras<'a> {
    pub(crate) palette: Option<&'a AnsiPalette>,
    pub(crate) selection: Option<&'a TerminalSelection>,
    pub(crate) context_menu_action: Option<BoundAction>,
}

/// Emits the interactive terminal pane with optional fixed 49-style ANSI palette, drag selection,
/// and secondary-click context menu action.
pub(crate) fn emit_with_extras(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    focused: bool,
    focus_action: BoundAction,
    switch_session_route: Option<Route<u64>>,
    extras: TerminalEmitExtras<'_>,
) {
    let node = key("kode/terminal/root");
    writer.begin_container(node, context.styles.shell.dock.body);
    writer.on_click(focus_action);
    writer.a11y(SemanticRole::Document, &tr("terminal-title"));
    if let Some(menu_action) = extras.context_menu_action {
        writer.on_secondary_click(menu_action);
    }

    if !screen.sessions.is_empty() {
        emit_session_tabs(
            writer,
            context,
            &screen.sessions,
            switch_session_route,
            node.child(1),
        );
    }
    if screen.find_open {
        emit_find_bar(writer, context, screen, node.child(4));
    }

    emit_grid_body(writer, context, screen, focused, &extras, node.child(2));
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
                let (tab_window, start_idx) =
                    visible_terminal_tabs_for_width(sessions, terminal_rail_budget_px(context));
                if start_idx > 0
                    && let Some(route) = switch_session_route
                {
                    let prev = &sessions[start_idx - 1];
                    crate::workbench_app::emit::common::icon_source_button(
                        writer,
                        node.child(90),
                        context.styles.shell.controls.button,
                        crate::icons::KodeIcon::ChevronLeft.source(),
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
                    crate::workbench_app::emit::common::icon_source_button(
                        writer,
                        node.child(91),
                        context.styles.shell.controls.button,
                        crate::icons::KodeIcon::ChevronRight.source(),
                        context.styles.text.muted,
                        route.bind(next.id.raw()),
                    );
                }
            },
        );
    });
}

/// Computes the allocated pixel width for the terminal session tab rail.
fn terminal_rail_budget_px(context: &RenderContext<'_>) -> f32 {
    let in_side = context
        .shell
        .placement(crate::workbench_app::shell_state::PanelId::Terminal)
        .zone
        .dock_area()
        != crate::workbench_app::shell_state::DockArea::Bottom;
    if in_side {
        return 250.0;
    }
    (context.viewport.width.0 - 76.0 - 20.0).max(88.0)
}

/// Conservatively matches the `ControlStyles::button_for` tier width plus inter-pill gap.
fn estimate_chip_width_px(label: &str) -> f32 {
    let chars = label.chars().count();
    let pill = if chars <= 4 {
        64.0
    } else if chars <= 6 {
        76.0
    } else if chars <= 8 {
        92.0
    } else {
        112.0
    };
    pill + 6.0
}

/// Fits actual session-pill widths around the active tab after reserving both prev and next buttons.
fn visible_terminal_tabs_for_width(
    sessions: &[TerminalTabView],
    rail_width_px: f32,
) -> (&[TerminalTabView], usize) {
    if sessions.is_empty() {
        return (&[], 0);
    }
    let total_width: f32 = sessions
        .iter()
        .map(|s| estimate_chip_width_px(&s.label))
        .sum();
    if total_width <= rail_width_px {
        return (sessions, 0);
    }
    let budget = (rail_width_px - 88.0).max(64.0);
    let active = sessions.iter().position(|t| t.active).unwrap_or(0);
    let mut start = active;
    let mut end = active + 1;
    let mut used = estimate_chip_width_px(&sessions[active].label);
    loop {
        let mut grew = false;
        if end < sessions.len() {
            let w = estimate_chip_width_px(&sessions[end].label);
            if used + w <= budget {
                used += w;
                end += 1;
                grew = true;
            }
        }
        if start > 0 {
            let w = estimate_chip_width_px(&sessions[start - 1].label);
            if used + w <= budget {
                used += w;
                start -= 1;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    (&sessions[start..end], start)
}

/// Emits either lifecycle empty guidance or bounded monospace rows with ANSI runs and cursor.
fn emit_grid_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    focused: bool,
    extras: &TerminalEmitExtras<'_>,
    node: NodeKey,
) {
    writer.container(node, context.styles.shell.editor.lines_col, |writer| {
        let all_blank = screen.lines.iter().all(String::is_empty);
        if screen.is_starting && all_blank {
            let starting = tr("terminal-starting");
            writer.text_styled(node.child(1), context.styles.text.muted, &starting);
            return;
        }
        if let Some(reason) = screen.failure_reason.as_deref()
            && !screen.has_live_session
        {
            let msg = tr_args("terminal-start-failed", &[("reason", ArgValue::Str(reason))]);
            writer.text_styled(node.child(2), context.styles.text.error, &msg);
            let hint = tr("terminal-click-to-type");
            writer.text_styled(node.child(3), context.styles.text.dim, &hint);
            return;
        }
        if screen.is_exited && !screen.has_live_session {
            let exited = tr("terminal-exited-hint");
            let hint = tr("terminal-click-to-type");
            writer.text_styled(node.child(4), context.styles.text.muted, &exited);
            writer.text_styled(node.child(5), context.styles.text.dim, &hint);
            return;
        }
        if screen.lines.is_empty() {
            let area = context
                .shell
                .placement(crate::workbench_app::shell_state::PanelId::Terminal)
                .zone
                .dock_area();
            let msg = if context.view.pane_heights.terminal_visible_rows(
                context.viewport.height.0,
                context.drawer,
                context.diff_toolbar,
                area,
            ) == 0
            {
                tr("terminal-insufficient-height")
            } else {
                tr("terminal-click-to-type")
            };
            writer.text_styled(node.child(6), context.styles.text.dim, &msg);
            return;
        }

        let cursor_style = if focused {
            context.styles.text.accent
        } else {
            context.styles.text.dim
        };
        let area = context.shell.placement(crate::workbench_app::shell_state::PanelId::Terminal).zone.dock_area();
        let budget = context.view.pane_heights.terminal_visible_rows(context.viewport.height.0, context.drawer, context.diff_toolbar, area);
        let visible = screen.lines.len().min(budget.max(1));
        for (row_idx, line) in screen.lines.iter().take(visible).enumerate() {
            let row_node = node.child(100 + row_idx as u64);
            let runs = screen
                .style_runs
                .get(row_idx)
                .map_or(&[][..], Vec::as_slice);
            let cursor_col = screen
                .cursor
                .and_then(|(c_row, c_col)| (c_row == row_idx).then_some(c_col));
            let abs_row = screen.first_abs_row.saturating_add(row_idx);
            let block = screen
                .command_blocks
                .iter()
                .find(|b| b.abs_row == abs_row as u64);
            let row_spec = RowSpec {
                line,
                runs,
                abs_row,
                cursor_col,
                cursor_style,
                block,
            };
            emit_terminal_row(writer, context, row_spec, extras, row_node);
        }
    });
}

/// Per-row emission inputs packed to keep internal helper signatures concise.
struct RowSpec<'a> {
    line: &'a str,
    runs: &'a [AnsiStyleRun],
    abs_row: usize,
    cursor_col: Option<usize>,
    cursor_style: StyleId,
    block: Option<&'a crate::workbench_app::terminal::layout_state::CommandBlockRowView>,
}

/// Emits one fixed-height monospace terminal row with command-block gutter, ANSI spans, and cursor.
fn emit_terminal_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: RowSpec<'_>,
    extras: &TerminalEmitExtras<'_>,
    node: NodeKey,
) {
    let base_style = extras
        .palette
        .map_or(context.styles.syntax.body, |p| p.fg[0]);
    writer.container(node, context.styles.shell.editor.row, |writer| {
        if let Some(block) = row.block {
            emit_command_block_gutter(writer, context, block, node.child(10));
        }
        writer.container(
            node.child(1),
            context.styles.shell.editor.code_layer,
            |writer| {
                if let Some(col) = row.cursor_col {
                    let (rendered, cursor_range) = format_line_with_cursor(row.line, col);
                    if context.shell.active_input
                        == crate::workbench_app::shell_state::ActiveInput::Terminal
                        && let Some(ime) = context.ime_composition.filter(|c| !c.is_empty())
                    {
                        let base = rendered.trim_end_matches('\u{2588}');
                        crate::workbench_app::emit::editor::ime_preedit::emit_field_with_preedit(
                            writer,
                            context,
                            node.child(2),
                            base,
                            base_style,
                            ime,
                        );
                    } else {
                        let (spans, highlights) = project_row_decorations(
                            &rendered,
                            row.runs,
                            row.abs_row,
                            Some((cursor_range, row.cursor_style)),
                            extras.palette,
                            extras.selection,
                        );
                        emit_styled_text(
                            writer,
                            node.child(2),
                            &rendered,
                            base_style,
                            &spans,
                            &highlights,
                        );
                    }
                } else if row.line.is_empty() {
                    writer.text_static(node.child(2), base_style, "");
                } else {
                    let (spans, highlights) = project_row_decorations(
                        row.line,
                        row.runs,
                        row.abs_row,
                        None,
                        extras.palette,
                        extras.selection,
                    );
                    emit_styled_text(
                        writer,
                        node.child(2),
                        row.line,
                        base_style,
                        &spans,
                        &highlights,
                    );
                }
            },
        );
    });
}

/// Emits text with validated foreground spans and optional background highlights.
fn emit_styled_text(
    writer: &mut SlotWriter,
    node: NodeKey,
    text: &str,
    base_style: StyleId,
    spans: &[TextPaintSpan],
    highlights: &[TextHighlight],
) {
    if !spans.is_empty() {
        writer.text_spans(node, text, spans, base_style);
    } else {
        writer.text_styled(node, base_style, text);
    }
    if !highlights.is_empty() {
        writer.text_highlights(highlights);
    }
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
            tr("terminal-starting")
        } else if screen.is_exited && !screen.has_live_session {
            tr("terminal-exited-hint")
        } else if !focused {
            tr("terminal-click-to-type")
        } else if screen.has_live_session {
            tr("terminal-focused-hint")
        } else {
            tr("terminal-click-to-type")
        };
        writer.text_styled(node.child(1), context.styles.text.status, &hint);
        writer.begin_container(node.child(2), context.styles.shell.frame.spacer);
        writer.end();
        writer.text_styled(node.child(3), context.styles.text.dim, &screen.status_label);
    });
}

/// Emits the compact `260x28` terminal find bar indicator when `Ctrl+F` search is active.
fn emit_find_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    node: NodeKey,
) {
    writer.begin_container(node, context.styles.shell.dock.commit_bar);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        crate::workbench_app::terminal::find::TERMINAL_FIND_WIDTH_PX,
        crate::workbench_app::terminal::find::TERMINAL_FIND_HEIGHT_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W
            | kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    let label = tr_args(
        "terminal-find-label",
        &[
            ("query", ArgValue::Str(&screen.find_query)),
            ("matches", ArgValue::Str(&screen.find_match_label)),
        ],
    );
    writer.text_styled(node.child(1), context.styles.text.body, &label);
    writer.end();
}

/// Emits the `14px` OSC-133 command block gutter marker (exit status stripe, fold icon, duration).
fn emit_command_block_gutter(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    block: &crate::workbench_app::terminal::layout_state::CommandBlockRowView,
    node: NodeKey,
) {
    let style = match block.exit_code {
        Some(0) => context.styles.text.git_a,
        Some(_) => context.styles.text.error,
        None => context.styles.text.dim,
    };
    let icon = if block.foldable && block.folded {
        crate::icons::KodeIcon::ChevronRight
    } else {
        crate::icons::KodeIcon::ChevronDown
    };
    writer.begin_container(node, context.styles.shell.frame.topbar_group);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        crate::workbench_app::terminal::layout_state::COMMAND_BLOCK_GUTTER_PX,
        0.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W,
    ) {
        writer.set_layout_override(ov);
    }
    writer.icon_source(node.child(1), icon.source(), style);
    if let Some(badge) = block.duration_badge.as_deref() {
        writer.text_styled(node.child(2), context.styles.text.dim, badge);
    }
    writer.end();
}
