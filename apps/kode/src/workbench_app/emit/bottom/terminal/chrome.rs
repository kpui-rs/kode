// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal interactive find bar (`Aa`, `.*`, cursor display), profile picker, and OSC-133 gutter.

use crate::icons::KodeIcon;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::{
    RenderContext, command_action, icon_button_a11y, text_button,
};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::terminal_g1::{
    RAW_CLEAR_SCROLLBACK, RAW_FIND_OPEN, RAW_FIND_CLOSE, RAW_FIND_NEXT, RAW_FIND_PREV,
    RAW_FIND_TOGGLE_CASE, RAW_FIND_TOGGLE_REGEX, RAW_PROFILE_BASE, RAW_RESTART_SESSION,
    RAW_SCROLL_TO_BOTTOM, RAW_SPLIT_HORIZONTAL, RAW_SPLIT_VERTICAL, RAW_TOGGLE_PROFILE_MENU,
};
use crate::workbench_app::terminal::TerminalScreenView;
use crate::workbench_app::terminal::dialogs::clamp_char_boundary;

/// Emits UIA-labeled lifecycle, scrollback, profile, split, and find controls in the header.
pub(crate) fn emit_header_tools(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    if context.view.terminal.scroll_offset > 0 {
        icon_button_a11y(
            writer,
            parent.child(16),
            context.styles.shell.controls.icon_button,
            KodeIcon::ArrowDown,
            context.styles.text.accent,
            context.routes.terminal_g1.bind(RAW_SCROLL_TO_BOTTOM),
            (SemanticRole::Button, &tr("terminal-scroll-to-bottom")),
        );
    }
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
    icon_button_a11y(
        writer,
        parent.child(17),
        context.styles.shell.controls.icon_button,
        KodeIcon::Trash,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_CLEAR_SCROLLBACK),
        (SemanticRole::Button, &tr("terminal-clear-scrollback")),
    );
    icon_button_a11y(
        writer,
        parent.child(18),
        context.styles.shell.controls.icon_button,
        KodeIcon::Refresh,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_RESTART_SESSION),
        (SemanticRole::Button, &tr("terminal-restart")),
    );
}

/// Emits the interactive terminal find bar with caret-aware query, `Aa`/`.*` toggles, and nav.
pub(super) fn emit_find_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    node: NodeKey,
) {
    writer.begin_container(node, context.styles.shell.dock.commit_bar);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        crate::workbench_app::terminal::find::TERMINAL_FIND_WIDTH_PX + 72.0,
        crate::workbench_app::terminal::find::TERMINAL_FIND_HEIGHT_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    let pos = clamp_char_boundary(&screen.find_query, screen.find_cursor_byte);
    let query_with_caret = format!(
        "{}|{}",
        &screen.find_query[..pos],
        &screen.find_query[pos..]
    );
    let label = if screen.find_regex_error.is_some() {
        format!("{query_with_caret} (!)")
    } else {
        format!("{query_with_caret} ({})", screen.find_match_label)
    };
    let text_style = if screen.find_regex_error.is_some() {
        context.styles.text.error
    } else {
        context.styles.text.body
    };
    writer.text_styled(node.child(1), text_style, &label);
    writer.begin_container(node.child(2), context.styles.shell.frame.spacer);
    writer.end();
    emit_find_toggles(writer, context, screen, node);
    icon_button_a11y(
        writer,
        node.child(3),
        context.styles.shell.controls.icon_button,
        KodeIcon::ArrowUp,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_PREV),
        (SemanticRole::Button, &tr("terminal-find-prev")),
    );
    icon_button_a11y(
        writer,
        node.child(4),
        context.styles.shell.controls.icon_button,
        KodeIcon::ArrowDown,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_NEXT),
        (SemanticRole::Button, &tr("terminal-find-next")),
    );
    icon_button_a11y(
        writer,
        node.child(5),
        context.styles.shell.controls.icon_button,
        KodeIcon::Close,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_CLOSE),
        (SemanticRole::Button, &tr("terminal-find-close")),
    );
    writer.end();
}

/// Emits the `Aa` case-sensitive and `.*` regex toggle buttons inside the terminal find bar.
fn emit_find_toggles(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    screen: &TerminalScreenView,
    node: NodeKey,
) {
    text_button(
        writer,
        node.child(6),
        context
            .styles
            .shell
            .controls
            .button_for("Aa", screen.find_case_sensitive),
        "Aa",
        if screen.find_case_sensitive {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        },
        context.routes.terminal_g1.bind(RAW_FIND_TOGGLE_CASE),
    );
    text_button(
        writer,
        node.child(7),
        context
            .styles
            .shell
            .controls
            .button_for(".*", screen.find_regex),
        ".*",
        if screen.find_regex {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        },
        context.routes.terminal_g1.bind(RAW_FIND_TOGGLE_REGEX),
    );
}

/// Emits clickable shell profile chips highlighting the active/default profile with a checkmark.
pub(super) fn emit_profile_picker_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    profiles: &[String],
    active_profile_idx: Option<usize>,
    node: NodeKey,
) {
    if profiles.is_empty() {
        return;
    }
    writer.container(node, context.styles.shell.dock.commit_bar, |writer| {
        for (idx, label) in profiles.iter().enumerate() {
            let is_active = active_profile_idx == Some(idx);
            let chip = node.child(10 + idx as u64);
            let pill_style = if is_active {
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&format!("  {label}"), true)
            } else {
                context.styles.shell.controls.button_for(label, false)
            };
            let fg = if is_active {
                context.styles.text.white
            } else {
                context.styles.text.body
            };
            writer.container(chip, pill_style, |writer| {
                writer.on_click(
                    context
                        .routes
                        .terminal_g1
                        .bind(RAW_PROFILE_BASE + idx as u64),
                );
                writer.a11y(SemanticRole::Button, label);
                if is_active {
                    writer.icon_source(
                        chip.child(1),
                        KodeIcon::Check.source(),
                        context.styles.text.white,
                    );
                }
                writer.text_styled(chip.child(2), fg, label);
            });
        }
    });
}

/// Emits the `14px` OSC-133 command block gutter marker (exit status stripe, fold icon, duration).
pub(super) fn emit_command_block_gutter(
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
    if block.foldable {
        let icon = if block.folded {
            KodeIcon::ChevronRight
        } else {
            KodeIcon::ChevronDown
        };
        writer.icon_source(node.child(1), icon.source(), style);
    } else {
        // Subtle prompt status dot for OSC 133;A lines that are not foldable (< 3 output lines).
        writer.text_static(node.child(1), style, "\u{25CF}");
    }
    if let Some(badge) = block.duration_badge.as_deref() {
        writer.text_styled(node.child(2), context.styles.text.dim, badge);
    }
    writer.end();
}
