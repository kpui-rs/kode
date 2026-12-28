// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal context menu actions (`Copy`, `Paste`, `Split`, `Profile`, `Dock`, `Kill`).

use crate::icons::KodeIcon;
use kpui::kernel::SlotWriter;

use crate::workbench_app::emit::RenderContext;
use crate::workbench_app::emit::common::{command_action, key, spacer};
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
    ///
    /// The order stays stable because `terminal_g1` dispatches by index. Dangerous session-level
    /// actions remain last so they are never adjacent to the frequently used edit actions.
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

    /// Returns the canonical shortcut hint displayed in the menu's right-aligned column.
    const fn shortcut(self) -> &'static str {
        match self {
            Self::Copy => "Ctrl+C",
            Self::Paste => "Ctrl+V",
            Self::SelectAll => "Ctrl+A",
            Self::Find => "Ctrl+F",
            _ => "",
        }
    }

    /// Returns `true` for destructive actions rendered with the error ink.
    const fn is_dangerous(self) -> bool {
        matches!(self, Self::KillSession)
    }

    /// Returns whether a divider belongs above this action, matching the IDEA grouping.
    const fn starts_section(self) -> bool {
        matches!(self, Self::SplitHorizontal | Self::KillSession)
    }
}

/// Emits the terminal right-click context menu card when open.
///
/// Rows share the same icon column, shortcut column, and padding as `menu.rs`; section dividers
/// separate edit, layout, and destructive groups. The card still absorbs clicks with `Noop` so
/// clicks never reach the terminal grid beneath it.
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
        for (idx, (action, label_key)) in TerminalContextAction::ALL.iter().enumerate() {
            if action.starts_section() {
                let divider = root.child(50 + idx as u64);
                writer.begin_container(divider, context.styles.splitters.horizontal_line);
                writer.end();
            }
            let label = tr(label_key);
            let is_dangerous = action.is_dangerous();
            let row = root.child(100 + idx as u64);
            writer.begin_container(row, context.styles.shell.controls.menu_item);
            writer.on_click(
                context
                    .routes
                    .terminal_g1
                    .bind(RAW_ACTION_BASE + idx as u64),
            );
            let icon_ink = if is_dangerous {
                context.styles.text.error
            } else {
                context.styles.text.muted
            };
            writer.icon_source(row.child(1), KodeIcon::File.source(), icon_ink);
            let label_ink = if is_dangerous {
                context.styles.text.error
            } else {
                context.styles.text.body
            };
            writer.text_styled(row.child(2), label_ink, &label);
            let shortcut = action.shortcut();
            if !shortcut.is_empty() {
                spacer(writer, context, row.child(3));
                writer.text_styled(row.child(4), context.styles.text.dim, shortcut);
            }
            writer.end();
        }
    });
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::TerminalContextAction;

    #[test]
    fn terminal_menu_keeps_edit_first_and_danger_last_with_section_boundaries() {
        assert_eq!(TerminalContextAction::ALL.len(), 12);
        assert_eq!(TerminalContextAction::ALL[0].0, TerminalContextAction::Copy);
        assert_eq!(
            TerminalContextAction::ALL[11].0,
            TerminalContextAction::KillSession
        );
        assert!(TerminalContextAction::Copy.shortcut().starts_with("Ctrl+"));
        assert!(TerminalContextAction::KillSession.is_dangerous());
        assert!(TerminalContextAction::SplitHorizontal.starts_section());
        assert!(TerminalContextAction::KillSession.starts_section());
    }
}
