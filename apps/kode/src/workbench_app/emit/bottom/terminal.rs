// @author kongweiguang
#![deny(unsafe_code)]

//! Interactive terminal dock body with session tab chips, ANSI runs, selection, and block cursor.

mod chrome;
mod projection;
mod row_emit;
mod split;
#[cfg(test)]
mod split_tests;
mod tabs;

pub(crate) use self::chrome::emit_header_tools;
pub(crate) use self::tabs::emit_session_tabs_inline;

use kpui::prelude::{BoundAction, NodeKey, Route, SemanticRole, SlotWriter};

use self::chrome::{emit_find_bar, emit_profile_picker_bar};
use self::row_emit::{TerminalRowSpec, emit_terminal_row};
use super::super::common::{RenderContext, command_action, key, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::terminal::{AnsiPalette, TerminalScreenView, TerminalSelection};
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

    // Session tabs are merged into the single-row bottom header (see `emit/bottom.rs`);
    // the body only carries transient find/profile bars and the terminal grid.
    if screen.profile_menu_open {
        emit_profile_picker_bar(
            writer,
            context,
            &screen.available_profiles,
            screen.active_profile_idx,
            node.child(5),
        );
    }
    if screen.find_open {
        emit_find_bar(writer, context, screen, node.child(4));
    }

    let area = context
        .shell
        .placement(crate::workbench_app::shell_state::PanelId::Terminal)
        .zone
        .dock_area();
    if screen.split_panes.len() >= 2 {
        let budget = context.view.pane_heights.terminal_visible_rows(
            context.viewport.height.0,
            context.drawer,
            context.diff_toolbar,
            area,
        );
        let bar_overhead_px = if screen.find_open {
            crate::workbench_app::chrome::tokens::TERMINAL_FIND_HEIGHT_PX
        } else {
            0.0
        } + if screen.profile_menu_open {
            crate::workbench_app::chrome::tokens::TERMINAL_FIND_HEIGHT_PX
        } else {
            0.0
        };
        split::emit_split_grid(
            writer,
            context,
            &screen.split_panes,
            screen.split_axis,
            screen.split_ratio,
            focused,
            bar_overhead_px,
            budget,
            switch_session_route,
            &extras,
            node.child(2),
        );
    } else {
        emit_grid_body(writer, context, screen, focused, &extras, node.child(2));
    }
    writer.end();
}

/// Emits either lifecycle empty guidance or bounded monospace rows with ANSI runs and cursor.
#[allow(
    clippy::too_many_lines,
    reason = "flat lifecycle branches plus bounded row loop share one cohesive grid body"
)]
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
            let msg = tr_args(
                "terminal-start-failed",
                &[("reason", ArgValue::Str(reason))],
            );
            writer.text_styled(node.child(2), context.styles.text.error, &msg);
            let retry = tr("terminal-restart");
            text_button(
                writer,
                node.child(3),
                context.styles.shell.controls.button_for(&retry, false),
                &retry,
                context.styles.text.body,
                command_action(context, Command::NewTerminal),
            );
            return;
        }
        if screen.is_exited && !screen.has_live_session {
            let exited = tr("terminal-exited-hint");
            writer.text_styled(node.child(4), context.styles.text.muted, &exited);
            let restart = tr("terminal-restart");
            text_button(
                writer,
                node.child(5),
                context.styles.shell.controls.button_for(&restart, false),
                &restart,
                context.styles.text.body,
                command_action(context, Command::NewTerminal),
            );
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
                tr("terminal-starting")
            };
            writer.text_styled(node.child(6), context.styles.text.status, &msg);
            return;
        }

        let cursor_style = if focused {
            context.styles.text.accent
        } else {
            context.styles.text.dim
        };
        let area = context
            .shell
            .placement(crate::workbench_app::shell_state::PanelId::Terminal)
            .zone
            .dock_area();
        let budget = context.view.pane_heights.terminal_visible_rows(
            context.viewport.height.0,
            context.drawer,
            context.diff_toolbar,
            area,
        );
        let visible = screen.lines.len().min(budget.max(1));
        let base_style = extras
            .palette
            .map_or(context.styles.syntax.body, |p| p.fg[0]);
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
            let row_spec = TerminalRowSpec {
                line,
                runs,
                abs_row,
                cursor_col,
                cursor_style,
                base_style,
                block,
                selection: extras.selection,
                find_matches: &screen.find_matches,
                allow_ime_preedit: true,
            };
            emit_terminal_row(writer, context, row_spec, extras, row_node);
        }
    });
}
