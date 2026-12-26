// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal interactive find bar, shell profile picker bar, and OSC-133 command-block gutter.

use kode_core::i18n::ArgValue;
use kpui::prelude::{IconId, NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, icon_button_a11y, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::terminal_g1::{
    RAW_FIND_CLOSE, RAW_FIND_NEXT, RAW_FIND_PREV, RAW_PROFILE_BASE,
};
use crate::workbench_app::terminal::TerminalScreenView;

/// Emits the interactive terminal find bar with query readout and Prev/Next/Close buttons.
pub(super) fn emit_find_bar(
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
        kpui::prelude::LayoutOverrideFlags::FIXED_H,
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
    writer.begin_container(node.child(2), context.styles.shell.frame.spacer);
    writer.end();
    icon_button_a11y(
        writer,
        node.child(3),
        context.styles.shell.controls.icon_button,
        IconId::ArrowUp,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_PREV),
        (SemanticRole::Button, &tr("terminal-find-prev")),
    );
    icon_button_a11y(
        writer,
        node.child(4),
        context.styles.shell.controls.icon_button,
        IconId::ArrowDown,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_NEXT),
        (SemanticRole::Button, &tr("terminal-find-next")),
    );
    icon_button_a11y(
        writer,
        node.child(5),
        context.styles.shell.controls.icon_button,
        IconId::Close,
        context.styles.text.muted,
        context.routes.terminal_g1.bind(RAW_FIND_CLOSE),
        (SemanticRole::Button, &tr("terminal-find-close")),
    );
    writer.end();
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
            crate::icons::KodeIcon::ChevronRight
        } else {
            crate::icons::KodeIcon::ChevronDown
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
