// @author kongweiguang

//! Independent bottom tool window with per-tool headers and dynamic full-body mode.

pub(crate) mod git_log;
pub(crate) mod problems;
mod terminal;
pub(crate) use self::terminal::MAX_TERMINAL_VISIBLE_ROWS;

use crate::icons::KodeIcon;
use kode_core::i18n::ArgValue;
use kpui::prelude::{SemanticRole, SlotWriter};

use super::common::{
    RenderContext, command_action, icon_button, icon_button_a11y, key, text_button,
};
use super::stripes::zone_raw;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::shell_state::PanelId;

/// Emits only the active bottom tool with continuous clamped height.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let panel = context.shell.bottom.active;
    let style = context.styles.shell.dock.bottom;
    let node = key("kode/bottom");
    writer.begin_container(node, style);
    writer.on_wheel(context.routes.w10.node_wheel.bind(3));
    writer.a11y(
        SemanticRole::Pane,
        &tr_args(
            "terminal-panel-suffix",
            &[("name", ArgValue::Str(&panel.label()))],
        ),
    );
    emit_header(writer, context, panel, node);
    writer.begin_container(node.child(3), context.styles.shell.git_diff.diff_divider_h);
    writer.end();
    writer.container(node.child(1), context.styles.shell.dock.body, |writer| {
        emit_body(writer, context, panel);
    });
    writer.end();
}

/// Emits a tool's own compact 30px header, never a shared cross-tool tab strip.
fn emit_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panel: PanelId,
    parent: kpui::prelude::NodeKey,
) {
    let node = parent.child(2);
    writer.begin_container(node, context.styles.shell.dock.header);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        0.0,
        30.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.a11y(SemanticRole::Toolbar, &tr("terminal-bottom-toolbar"));
    emit_header_leading(writer, context, panel, node);
    emit_header_tools(writer, context, panel, node);
    writer.end();
}

/// Emits the tool title and only that tool's independent subtabs.
fn emit_header_leading(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panel: PanelId,
    parent: kpui::prelude::NodeKey,
) {
    writer.container(
        parent.child(1),
        context.styles.shell.frame.topbar_group,
        |writer| {
            let panel_title = panel.label();
            writer.text_styled(parent.child(2), context.styles.text.title, &panel_title);
            match panel {
                PanelId::Git => emit_git_header_tabs(writer, context, parent),
                PanelId::Problems => {
                    subtab(
                        writer,
                        context,
                        parent.child(3),
                        &tr("terminal-bottom-current-file"),
                        !context.shell.problems_project,
                        Command::ProblemsCurrent,
                    );
                    subtab(
                        writer,
                        context,
                        parent.child(4),
                        &tr("terminal-bottom-project"),
                        context.shell.problems_project,
                        Command::ProblemsProject,
                    );
                }
                PanelId::Terminal => {
                    // Single-row header: title, session tabs, then the action tools on the right.
                    terminal::emit_session_tabs_inline(
                        writer,
                        context,
                        &context.view.terminal.sessions,
                        Some(context.routes.switch_terminal_session),
                        parent.child(6),
                    );
                }
                _ => {}
            }
        },
    );
}

/// Emits terminal lifecycle and overflow tools.
fn emit_header_tools(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    panel: PanelId,
    parent: kpui::prelude::NodeKey,
) {
    writer.container(
        parent.child(5),
        context.styles.shell.frame.topbar_group,
        |writer| {
            if panel == PanelId::Terminal {
                emit_terminal_header_tools(writer, context, parent);
            }
            let zone = context.shell.placement(panel).zone;
            icon_button(
                writer,
                parent.child(9),
                context.styles.shell.controls.icon_button,
                KodeIcon::MoreVertical,
                context.styles.text.muted,
                context.routes.toggle_overflow.bind(zone_raw(zone)),
            );
            if panel == PanelId::Git {
                icon_button_a11y(
                    writer,
                    parent.child(14),
                    context.styles.shell.controls.icon_button,
                    KodeIcon::Minus,
                    context.styles.text.muted,
                    command_action(context, Command::ToggleBottomDock),
                    (SemanticRole::Button, &tr("git-w21-minimize")),
                );
            }
        },
    );
}

/// Emits UIA-labeled lifecycle, profile, split, and find controls in the terminal header.
fn emit_terminal_header_tools(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: kpui::prelude::NodeKey,
) {
    use crate::workbench_app::messages::terminal_g1::{
        RAW_FIND_OPEN, RAW_SPLIT_HORIZONTAL, RAW_SPLIT_VERTICAL, RAW_TOGGLE_PROFILE_MENU,
    };
    icon_button_a11y(
        writer,
        parent.child(7),
        context.styles.shell.controls.icon_button,
        KodeIcon::Plus,
        context.styles.text.muted,
        command_action(context, Command::NewTerminal),
        (SemanticRole::Button, &tr("terminal-new-tab")),
    );
    icon_button_a11y(
        writer,
        parent.child(13),
        context.styles.shell.controls.icon_button,
        KodeIcon::ChevronDown,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_TOGGLE_PROFILE_MENU),
        (SemanticRole::Button, &tr("terminal-profile-picker")),
    );
    icon_button_a11y(
        writer,
        parent.child(10),
        context.styles.shell.controls.icon_button,
        KodeIcon::DiffSideBySide,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_SPLIT_VERTICAL),
        (SemanticRole::Button, &tr("terminal-split-right")),
    );
    icon_button_a11y(
        writer,
        parent.child(11),
        context.styles.shell.controls.icon_button,
        KodeIcon::DiffTopBottom,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_SPLIT_HORIZONTAL),
        (SemanticRole::Button, &tr("terminal-split-down")),
    );
    icon_button_a11y(
        writer,
        parent.child(12),
        context.styles.shell.controls.icon_button,
        KodeIcon::Search,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_OPEN),
        (SemanticRole::Button, &tr("terminal-find-button")),
    );
}

/// Emits one independent subtab with explicit idempotent activation commands.
fn subtab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    label: &str,
    active: bool,
    command: Command,
) {
    let style = if active {
        context.styles.shell.git_diff.log_header_tab_active
    } else {
        context.styles.shell.git_diff.log_header_tab
    };
    let foreground = if active {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    text_button(
        writer,
        node,
        style,
        label,
        foreground,
        command_action(context, command),
    );
}

/// Emits the Git dock `Log` / `Console` / `Reflog` subtabs and the contextual `+` control.
fn emit_git_header_tabs(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: kpui::prelude::NodeKey,
) {
    use crate::workbench_app::controller::git_commit::branch_ops::w23_safety::{
        ACTION_W23_CONSOLE_TAB, ACTION_W23_LOG_TAB, ACTION_W23_REFLOG_TAB, encode_w23_action,
    };
    let console_hidden = context.view.git_log.console_tab_hidden;
    let reflog_active = context.shell.branch_flow.w23.reflog_active;
    let w23_route = context.routes.extra_w9.branch_toggle_menu;
    let log_active = !context.shell.git_console && !reflog_active;
    let log_lbl = tr("terminal-bottom-log");
    let log_action = if reflog_active { w23_route.bind(encode_w23_action(ACTION_W23_LOG_TAB, 0)) } else { command_action(context, Command::GitLog) };
    text_button(writer, parent.child(3), if log_active { context.styles.shell.git_diff.log_header_tab_active } else { context.styles.shell.git_diff.log_header_tab }, &log_lbl, if log_active { context.styles.text.body } else { context.styles.text.muted }, log_action);
    if !console_hidden || context.shell.git_console {
        emit_git_console_tab(writer, context, parent.child(4), context.shell.git_console && !reflog_active, reflog_active.then(|| w23_route.bind(encode_w23_action(ACTION_W23_CONSOLE_TAB, 0))));
    }
    let reflog_lbl = tr("git-w23-reflog-tab");
    text_button(writer, parent.child(15), if reflog_active { context.styles.shell.git_diff.log_header_tab_active } else { context.styles.shell.git_diff.log_header_tab }, &reflog_lbl, if reflog_active { context.styles.text.body } else { context.styles.text.muted }, w23_route.bind(encode_w23_action(ACTION_W23_REFLOG_TAB, 0)));
    let plus_action = if console_hidden {
        context.routes.git_log_select_branch.bind(crate::workbench_app::controller::GitLogController::ref_show_console_tab_payload())
    } else {
        super::common::g3_action(context, crate::workbench_app::messages::G3Command::GitLogClearFilters)
    };
    let plus_label = if console_hidden { tr("git-w21-new-console") } else { tr("git-w22-new-log-tab") };
    icon_button_a11y(writer, parent.child(8), context.styles.shell.controls.icon_button, KodeIcon::Plus, context.styles.text.muted, plus_action, (SemanticRole::Button, &plus_label));
}

/// Emits the Git `Console` subtab with an inline close glyph returning to `Log`.
fn emit_git_console_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    active: bool,
    override_action: Option<kpui::prelude::BoundAction>,
) {
    let style = if active {
        context.styles.shell.git_diff.log_header_tab_active
    } else {
        context.styles.shell.git_diff.log_header_tab
    };
    let fg = if active {
        context.styles.text.body
    } else {
        context.styles.text.muted
    };
    writer.begin_container(node, style);
    writer.on_click(override_action.unwrap_or_else(|| command_action(context, Command::GitConsole)));
    writer.a11y(SemanticRole::Tab, &tr("terminal-bottom-console"));
    writer.text_styled(node.child(1), fg, &tr("terminal-bottom-console"));
    let close = node.child(2);
    writer.begin_container(close, context.styles.shell.frame.fit_row);
    writer.on_click(
        context.routes.git_log_select_branch.bind(
            crate::workbench_app::controller::GitLogController::ref_hide_console_tab_payload(),
        ),
    );
    writer.a11y(SemanticRole::Button, &tr("git-w21-close-tab"));
    writer.text_static(close.child(1), context.styles.text.dim, " \u{00d7}");
    writer.end();
    writer.end();
}

/// Emits the active terminal pane with the pre-registered fixed 49-style ANSI palette.
fn emit_terminal_panel(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    terminal::emit_with_extras(
        writer,
        context,
        &context.view.terminal,
        context.shell.active_input == crate::workbench_app::shell_state::ActiveInput::Terminal,
        command_action(context, Command::FocusTerminal),
        Some(context.routes.switch_terminal_session),
        terminal::TerminalEmitExtras {
            palette: Some(&context.styles.ansi_palette),
            selection: context.terminal_selection,
            context_menu_action: Some(
                context
                    .routes
                    .terminal_g1
                    .bind(crate::workbench_app::messages::terminal_g1::RAW_TOGGLE_MENU),
            ),
        },
    );
}

/// Emits a bottom tool body, also reused when that tool is reassigned to a side dock.
pub(crate) fn emit_side_body(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    emit_body(writer, context, panel);
}

/// Routes body content without introducing shared header tabs or closing live sessions.
fn emit_body(writer: &mut SlotWriter, context: &RenderContext<'_>, panel: PanelId) {
    let node = key("kode/bottom/body");
    writer.container(node, context.styles.shell.dock.body, |writer| match panel {
        PanelId::Git => {
            if context.shell.branch_flow.w23.reflog_active {
                git_log::emit_reflog(writer, context);
            } else if context.shell.git_console {
                git_log::emit_console(writer, context);
            } else {
                git_log::emit_log(writer, context);
            }
        }
        PanelId::Terminal => emit_terminal_panel(writer, context),
        PanelId::Problems => {
            let (scope, counts, items) = if context.shell.problems_project {
                (
                    problems::ProblemsScope::Workspace,
                    context.view.project_diagnostics,
                    &context.view.problems_project,
                )
            } else {
                (
                    problems::ProblemsScope::CurrentFile,
                    context.view.diagnostics,
                    &context.view.problems_current,
                )
            };
            // Shared bottom header renders title + scope; the body adds one dim count line and the
            // grouped rows (or a short empty hint) without duplicating the panel title.
            let scope_label = match scope {
                problems::ProblemsScope::Workspace => tr("terminal-bottom-project"),
                problems::ProblemsScope::CurrentFile => tr("terminal-bottom-current-file"),
            };
            let summary = tr_args(
                "common-problems-summary",
                &[
                    ("scope", ArgValue::Str(&scope_label)),
                    ("errors", ArgValue::Int(counts.errors as i64)),
                    ("warnings", ArgValue::Int(counts.warnings as i64)),
                ],
            );
            writer.text_styled(node.child(1), context.styles.text.dim, &summary);
            let mut panel_state = problems::ProblemsPanelState::new();
            panel_state.scope = scope;
            problems::emit_problems_panel(
                writer,
                context,
                &panel_state,
                items,
                Some(context.routes.lsp_w9.problems_quick_fix),
            );
        }
        PanelId::Output => emit_output_panel(writer, context, node),
        PanelId::Search => super::project::emit_search_panel(writer, context),
        PanelId::Commit => super::project::commit::emit(writer, context),
        _ => {}
    });
}

/// Emits the real 6-channel `OutputHub` with `OutputChannel::Git` projected read-only from `GitConsoleLog`.
#[allow(
    clippy::too_many_lines,
    reason = "flat channel header plus bounded per-line output loop stays cohesive"
)]
fn emit_output_panel(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
) {
    use crate::workbench_app::messages::feedback::FeedbackMsg;
    use crate::workbench_app::services::output::{OutputChannel, OutputLevel};
    let hub = &context.shell.output_hub;
    let fb = &context.routes.feedback;
    let header = node.child(1);
    writer.container(header, context.styles.shell.frame.topbar_group, |writer| {
        for (idx, channel) in OutputChannel::ALL.into_iter().enumerate() {
            let active = channel == hub.active_channel;
            let btn = header.child(1 + idx as u64);
            text_button(
                writer,
                btn,
                context
                    .styles
                    .shell
                    .controls
                    .button_for(channel.label(), active),
                channel.label(),
                if active {
                    context.styles.text.white
                } else {
                    context.styles.text.muted
                },
                fb.bind(FeedbackMsg::SwitchOutputChannel(channel).encode()),
            );
        }
        let wrap_lbl = tr("common-output-wrap");
        text_button(
            writer,
            header.child(20),
            context
                .styles
                .shell
                .controls
                .button_for(&wrap_lbl, hub.word_wrap),
            &wrap_lbl,
            if hub.word_wrap {
                context.styles.text.white
            } else {
                context.styles.text.muted
            },
            fb.bind(FeedbackMsg::ToggleOutputWrap.encode()),
        );
        let tail_lbl = tr("common-output-tail");
        text_button(
            writer,
            header.child(21),
            context
                .styles
                .shell
                .controls
                .button_for(&tail_lbl, hub.tail_lock),
            &tail_lbl,
            if hub.tail_lock {
                context.styles.text.white
            } else {
                context.styles.text.muted
            },
            fb.bind(FeedbackMsg::ToggleOutputTail.encode()),
        );
        let clear_lbl = tr("common-output-clear");
        text_button(
            writer,
            header.child(22),
            context.styles.shell.controls.button_for(&clear_lbl, false),
            &clear_lbl,
            context.styles.text.muted,
            fb.bind(FeedbackMsg::ClearOutputChannel.encode()),
        );
    });
    let lines = hub.filtered_lines(hub.active_channel, &context.view.git_log.console_entries);
    if lines.is_empty() {
        let empty = tr("terminal-bottom-no-logs");
        writer.text_styled(node.child(2), context.styles.text.dim, &empty);
        return;
    }
    for (idx, line) in lines.iter().enumerate() {
        let style = match line.level {
            OutputLevel::Error => context.styles.text.error,
            OutputLevel::Warn => context.styles.text.warn,
            OutputLevel::Info => context.styles.text.body,
            OutputLevel::Trace => context.styles.text.dim,
        };
        writer.text_styled(node.child(10 + idx as u64), style, &line.format_display());
    }
}
