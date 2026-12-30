// @author kongweiguang
#![deny(unsafe_code)]

//! Single-row terminal session tab rail merged into the shared bottom header.

use kpui::prelude::{NodeKey, Route, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::terminal::TerminalTabView;

/// Emits the terminal session tabs inline inside the shared single-row bottom header.
///
/// The active tab uses a flat transparent style with a thin `3px` accent underline and always
/// shows a close (`×`) affordance; inactive tabs stay flat without a solid pill fill and reveal
/// no close affordance until they become active. Horizontal scrolling chevrons appear only when
/// the tab rail overflows the allocated header budget.
pub(crate) fn emit_session_tabs_inline(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    sessions: &[TerminalTabView],
    switch_session_route: Option<Route<u64>>,
    node: NodeKey,
) {
    if sessions.is_empty() {
        return;
    }
    writer.container(node, context.styles.shell.frame.topbar_group, |writer| {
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
            emit_tab_chip(
                writer,
                context,
                tab,
                switch_session_route,
                node.child(100 + tab.id.raw()),
            );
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
    });
}

/// Emits one terminal session tab chip supporting double-click rename and close affordance.
fn emit_tab_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    tab: &TerminalTabView,
    switch_session_route: Option<Route<u64>>,
    chip_node: NodeKey,
) {
    let style = if tab.active {
        context.styles.shell.dock.tool_tab_active
    } else {
        context.styles.shell.dock.tool_tab
    };
    let fg = if tab.active {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.container(chip_node, style, |writer| {
        if let Some(route) = switch_session_route {
            writer.on_click(route.bind(tab.id.raw()));
        }
        writer.on_double_click(
            context.routes.terminal_g1.bind(
                crate::workbench_app::messages::terminal_g1::RAW_RENAME_SESSION_BASE
                    + tab.id.raw(),
            ),
        );
        writer.a11y(SemanticRole::Button, &tab.label);
        if tab.renaming {
            let display = format_rename_display(
                &tab.rename_draft,
                tab.rename_cursor_byte,
                tab.rename_select_all,
            );
            let rename_fg = if tab.rename_select_all {
                context.styles.text.accent
            } else {
                context.styles.text.body
            };
            writer.begin_container(
                chip_node.child(1),
                context.styles.shell.controls.button_for(&display, true),
            );
            writer.text_styled(chip_node.child(3), rename_fg, &display);
            writer.end();
        } else {
            writer.text_styled(chip_node.child(1), fg, &tab.label);
        }
        if tab.active && !tab.renaming {
            let close = chip_node.child(2);
            writer.begin_container(close, context.styles.shell.controls.icon_button);
            writer.on_click(context.routes.terminal_g1.bind(
                crate::workbench_app::messages::terminal_g1::RAW_CLOSE_SESSION_BASE + tab.id.raw(),
            ));
            writer.a11y(SemanticRole::Button, &tr("terminal-close-tab"));
            writer.text_styled(close.child(1), context.styles.text.muted, "\u{00D7}");
            writer.end();
        }
    });
}

/// Formats the inline rename input text showing pre-selection or caret position cleanly.
fn format_rename_display(draft: &str, cursor_byte: usize, select_all: bool) -> String {
    if select_all {
        return format!("[{draft}]");
    }
    let pos = crate::workbench_app::terminal::dialogs::clamp_char_boundary(draft, cursor_byte);
    format!("{}|{}", &draft[..pos], &draft[pos..])
}

/// Computes the allocated pixel width for the terminal session tab rail.
pub(crate) fn terminal_rail_budget_px(context: &RenderContext<'_>) -> f32 {
    let in_side = context
        .shell
        .placement(crate::workbench_app::shell_state::PanelId::Terminal)
        .zone
        .dock_area()
        != crate::workbench_app::shell_state::DockArea::Bottom;
    if in_side {
        return 140.0;
    }
    // Reserve space for both stripes (76px), title (~64px), `+`/`v` (~58px), and right icons (~156px).
    (context.viewport.width.0 - 76.0 - 278.0).max(88.0)
}

/// Conservatively matches the tab-chip width plus inter-tab gap for both layout and popover anchor.
pub(crate) fn estimate_chip_width_px(label: &str) -> f32 {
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
pub(crate) fn visible_terminal_tabs_for_width(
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
