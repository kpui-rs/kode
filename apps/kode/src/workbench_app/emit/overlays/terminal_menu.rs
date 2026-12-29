// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal context menu actions (`Copy`, `Paste`, `Rename`, `Split`, `Kill`) and safety modals.

use crate::icons::KodeIcon;
use kode_core::i18n::LocaleId;
use kpui::kernel::SlotWriter;

use crate::workbench_app::emit::RenderContext;
use crate::workbench_app::emit::common::{command_action, key, spacer, text_button};
use crate::workbench_app::i18n::{app_locale, tr};
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::terminal_g1::{
    RAW_ACTION_BASE, RAW_CLOSE_MENU, RAW_CONFIRM_CLOSE_CANCEL, RAW_CONFIRM_CLOSE_OK,
    RAW_CONFIRM_PASTE_CANCEL, RAW_CONFIRM_PASTE_OK, RAW_CONFIRM_PASTE_TOGGLE_SUPPRESS,
};
use crate::workbench_app::terminal::dialogs::{PendingCloseConfirm, PendingMultilinePaste};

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
    Rename,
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
        (Self::Rename, "terminal-menu-rename"),
        (Self::MoveToBottom, "terminal-menu-move-bottom"),
        (Self::MoveToRight, "terminal-menu-move-right"),
        (Self::MoveToEditor, "terminal-menu-move-editor"),
        (Self::KillSession, "terminal-menu-kill"),
    ];

    /// Returns a distinct semantic icon for every terminal context menu item.
    pub(crate) const fn icon(self) -> KodeIcon {
        match self {
            Self::Copy => KodeIcon::Copy,
            Self::Paste => KodeIcon::Paste,
            Self::SelectAll => KodeIcon::Check,
            Self::Find => KodeIcon::Search,
            Self::Clear => KodeIcon::Trash,
            Self::SplitHorizontal => KodeIcon::DiffTopBottom,
            Self::SplitVertical => KodeIcon::DiffSideBySide,
            Self::SwitchProfile => KodeIcon::Terminal,
            Self::Rename => KodeIcon::Rename,
            Self::MoveToBottom => KodeIcon::ArrowDown,
            Self::MoveToRight => KodeIcon::ArrowRight,
            Self::MoveToEditor => KodeIcon::Code,
            Self::KillSession => KodeIcon::Close,
        }
    }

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

/// Emits the terminal context menu and any active terminal close or multiline-paste modals.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if context.view.terminal.menu_open {
        emit_context_menu(writer, context);
    }
    if let Some(pending) = context.view.terminal.pending_close.as_ref() {
        emit_close_confirm_modal(writer, context, pending);
    }
    if let Some(pending) = context.view.terminal.pending_paste.as_ref() {
        emit_paste_confirm_modal(writer, context, pending);
    }
}

/// Emits the right-click context menu card with distinct semantic icons and section dividers.
fn emit_context_menu(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let scrim = key("kode/overlay/terminal_menu_scrim");
    let root = key("kode/overlay/terminal_menu");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    writer.on_click(context.routes.terminal_g1.bind(RAW_CLOSE_MENU));
    writer.container(root, context.styles.shell.controls.menu, |writer| {
        writer.on_click(command_action(context, Command::Noop));
        for (idx, (action, label_key)) in TerminalContextAction::ALL.iter().enumerate() {
            if action.starts_section() {
                let divider = root.child(50 + idx as u64);
                writer.begin_container(divider, context.styles.splitters.horizontal_line);
                writer.end();
            }
            let label = match action {
                TerminalContextAction::Rename => tr_or(label_key, "Rename Tab", "重命名标签"),
                _ => tr(label_key),
            };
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
            writer.icon_source(row.child(1), action.icon().source(), icon_ink);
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

/// Emits the per-tab running-process close confirmation modal.
fn emit_close_confirm_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pending: &PendingCloseConfirm,
) {
    let scrim = key("kode/overlay/terminal_close_confirm_scrim");
    let dialog = key("kode/overlay/terminal_close_confirm");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    writer.on_click(context.routes.terminal_g1.bind(RAW_CONFIRM_CLOSE_CANCEL));
    writer.container(dialog, context.styles.shell.controls.dialog, |writer| {
        writer.on_click(command_action(context, Command::Noop));
        let title = tr_or(
            "terminal-close-confirm-title",
            "Close Terminal Session?",
            "关闭终端会话？",
        );
        let body = if pending.has_foreground_child {
            tr_or(
                "terminal-close-confirm-running",
                &format!(
                    "A process is still running in \"{}\". Closing will terminate it.",
                    pending.label
                ),
                &format!(
                    "“{}” 中仍有进程正在运行，关闭将终止该进程。",
                    pending.label
                ),
            )
        } else {
            tr_or(
                "terminal-close-confirm-always",
                &format!("Close terminal session \"{}\"?", pending.label),
                &format!("确定关闭终端会话“{}”？", pending.label),
            )
        };
        writer.text_styled(dialog.child(1), context.styles.text.title, &title);
        writer.text_styled(dialog.child(2), context.styles.text.muted, &body);
        writer.container(
            dialog.child(3),
            context.styles.shell.frame.topbar_group,
            |writer| {
                let close_lbl = tr_or("terminal-close-confirm-ok", "Close", "关闭");
                text_button(
                    writer,
                    dialog.child(10),
                    context.styles.shell.controls.button_for(&close_lbl, true),
                    &close_lbl,
                    context.styles.text.error,
                    context.routes.terminal_g1.bind(RAW_CONFIRM_CLOSE_OK),
                );
                let cancel_lbl = tr_or("common-cancel", "Cancel", "取消");
                text_button(
                    writer,
                    dialog.child(11),
                    context.styles.shell.controls.button_for(&cancel_lbl, false),
                    &cancel_lbl,
                    context.styles.text.body,
                    context.routes.terminal_g1.bind(RAW_CONFIRM_CLOSE_CANCEL),
                );
            },
        );
    });
    writer.end();
}

/// Emits the compact multiline-paste safety confirmation modal with preview and mute toggle.
fn emit_paste_confirm_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pending: &PendingMultilinePaste,
) {
    let scrim = key("kode/overlay/terminal_paste_confirm_scrim");
    let dialog = key("kode/overlay/terminal_paste_confirm");
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    writer.on_click(context.routes.terminal_g1.bind(RAW_CONFIRM_PASTE_CANCEL));
    writer.container(dialog, context.styles.shell.controls.dialog, |writer| {
        writer.on_click(command_action(context, Command::Noop));
        let title = tr_or(
            "terminal-paste-confirm-title",
            &format!("Paste {} lines into terminal?", pending.line_count),
            &format!("向终端粘贴 {} 行文本？", pending.line_count),
        );
        let note = tr_or(
            "terminal-paste-confirm-detail",
            "Bracketed paste is inactive; newlines may execute immediately.",
            "当前未启用括号粘贴，换行符可能会立即执行命令。",
        );
        writer.text_styled(dialog.child(1), context.styles.text.title, &title);
        writer.text_styled(dialog.child(2), context.styles.text.muted, &note);
        writer.container(
            dialog.child(3),
            context.styles.shell.editor.lines_col,
            |writer| {
                for (idx, line) in pending.preview_lines.iter().enumerate() {
                    writer.text_styled(dialog.child(20 + idx as u64), context.styles.syntax.body, line);
                }
            },
        );
        let toggle_lbl = tr_or(
            "terminal-paste-confirm-suppress",
            "Don't ask again for this session",
            "此会话不再提示",
        );
        let checkbox = if pending.suppress_for_session {
            format!("[x] {toggle_lbl}")
        } else {
            format!("[ ] {toggle_lbl}")
        };
        text_button(
            writer,
            dialog.child(4),
            context
                .styles
                .shell
                .controls
                .button_for(&checkbox, pending.suppress_for_session),
            &checkbox,
            context.styles.text.body,
            context
                .routes
                .terminal_g1
                .bind(RAW_CONFIRM_PASTE_TOGGLE_SUPPRESS),
        );
        writer.container(
            dialog.child(5),
            context.styles.shell.frame.topbar_group,
            |writer| {
                let paste_lbl = tr_or("terminal-paste-confirm-ok", "Paste", "粘贴");
                text_button(
                    writer,
                    dialog.child(10),
                    context.styles.shell.controls.button_for(&paste_lbl, true),
                    &paste_lbl,
                    context.styles.text.white,
                    context.routes.terminal_g1.bind(RAW_CONFIRM_PASTE_OK),
                );
                let cancel_lbl = tr_or("common-cancel", "Cancel", "取消");
                text_button(
                    writer,
                    dialog.child(11),
                    context.styles.shell.controls.button_for(&cancel_lbl, false),
                    &cancel_lbl,
                    context.styles.text.body,
                    context.routes.terminal_g1.bind(RAW_CONFIRM_PASTE_CANCEL),
                );
            },
        );
    });
    writer.end();
}

/// Uses Fluent localization when present, falling back cleanly before Gate 4 `.ftl` updates land.
fn tr_or(key: &str, en: &str, zh: &str) -> String {
    let resolved = tr(key);
    if resolved != key {
        return resolved;
    }
    if matches!(app_locale(), LocaleId::ZhCn) {
        zh.to_owned()
    } else {
        en.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::TerminalContextAction;
    use crate::icons::KodeIcon;

    #[test]
    fn terminal_menu_keeps_edit_first_and_danger_last_with_section_boundaries() {
        assert_eq!(TerminalContextAction::ALL.len(), 13);
        assert_eq!(TerminalContextAction::ALL[0].0, TerminalContextAction::Copy);
        assert_eq!(
            TerminalContextAction::ALL[12].0,
            TerminalContextAction::KillSession
        );
        assert!(TerminalContextAction::Copy.shortcut().starts_with("Ctrl+"));
        assert!(TerminalContextAction::KillSession.is_dangerous());
        assert!(TerminalContextAction::SplitHorizontal.starts_section());
        assert!(TerminalContextAction::KillSession.starts_section());
        assert_ne!(TerminalContextAction::Copy.icon(), KodeIcon::File);
    }
}
