// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal interactive find bar (`Aa`, `.*`, cursor display), profile picker, and OSC-133 gutter.

use crate::icons::KodeIcon;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, icon_button_a11y, text_button};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::terminal_g1::{
    RAW_FIND_CLOSE, RAW_FIND_NEXT, RAW_FIND_PREV, RAW_FIND_TOGGLE_CASE, RAW_FIND_TOGGLE_REGEX,
    RAW_PROFILE_BASE,
};
use crate::workbench_app::terminal::TerminalScreenView;
use crate::workbench_app::terminal::dialogs::clamp_char_boundary;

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

/// Emits clickable shell profile chips (`PowerShell`, `CMD`, `Git Bash`, `WSL`) when expanded.
pub(super) fn emit_profile_picker_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    profiles: &[String],
    node: NodeKey,
) {
    if profiles.is_empty() {
        return;
    }
    writer.container(node, context.styles.shell.dock.commit_bar, |writer| {
        for (idx, label) in profiles.iter().enumerate() {
            text_button(
                writer,
                node.child(10 + idx as u64),
                context.styles.shell.controls.button_for(label, false),
                label,
                context.styles.text.body,
                context
                    .routes
                    .terminal_g1
                    .bind(RAW_PROFILE_BASE + idx as u64),
            );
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
