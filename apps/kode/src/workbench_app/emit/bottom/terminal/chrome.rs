// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal find overlay bar and OSC-133 command-block gutter emitters.

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::terminal::TerminalScreenView;

/// Emits the compact `260x28` terminal find bar indicator when `Ctrl+Shift+F` search is active.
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
