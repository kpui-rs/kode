// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal context menu actions (`Copy`, `Paste`, `Split`, `Profile`, `Dock`, `Kill`).

use kpui::kernel::SlotWriter;

use crate::workbench_app::emit::RenderContext;
use crate::workbench_app::emit::common::{command_action, key, text_button};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::terminal_g1::{RAW_ACTION_BASE, RAW_CLOSE_MENU};

/// Full context menu action contract for integrated terminal panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalContextAction {
    Copy,
    Paste,
    SelectAll,
    Find,
    Clear,
    SplitHorizontal,
    SplitVertical,
    SwitchProfile,
    MoveToBottom,
    MoveToRight,
    MoveToEditor,
    KillSession,
}

impl TerminalContextAction {
    /// Complete ordered menu items paired with their Fluent `.ftl` keys.
    pub(crate) const ALL: &'static [(Self, &'static str)] = &[
        (Self::Copy, "terminal-menu-copy"),
        (Self::Paste, "terminal-menu-paste"),
        (Self::SelectAll, "terminal-menu-select-all"),
        (Self::Find, "terminal-menu-find"),
        (Self::Clear, "terminal-menu-clear"),
        (Self::SplitHorizontal, "terminal-menu-split-h"),
        (Self::SplitVertical, "terminal-menu-split-v"),
        (Self::SwitchProfile, "terminal-menu-switch-profile"),
        (Self::MoveToBottom, "terminal-menu-move-bottom"),
        (Self::MoveToRight, "terminal-menu-move-right"),
        (Self::MoveToEditor, "terminal-menu-move-editor"),
        (Self::KillSession, "terminal-menu-kill"),
    ];
}

/// Emits the terminal right-click context menu card when open.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.view.terminal.menu_open {
        return;
    }
    let scrim = key("kode/overlay/terminal_menu_scrim");
    let root = key("kode/overlay/terminal_menu");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    writer.on_click(context.routes.terminal_g1.bind(RAW_CLOSE_MENU));
    writer.container(root, context.styles.shell.controls.menu, |writer| {
        // Absorb clicks on non-item card chrome so they never reach the grid/editor beneath.
        writer.on_click(command_action(context, Command::Noop));
        for (idx, (_, label_key)) in TerminalContextAction::ALL.iter().enumerate() {
            let label = tr(label_key);
            text_button(
                writer,
                root.child(idx as u64 + 1),
                context.styles.shell.controls.button,
                &label,
                context.styles.text.white,
                context
                    .routes
                    .terminal_g1
                    .bind(RAW_ACTION_BASE + idx as u64),
            );
        }
    });
    writer.end();
}
