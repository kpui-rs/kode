// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal context menu actions (`Copy`, `Paste`, `Split`, `Profile`, `Dock`, `Kill`).

use kpui::kernel::SlotWriter;

use crate::workbench_app::emit::RenderContext;
use crate::workbench_app::emit::common::{key, text_button};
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
    /// Complete ordered menu items displayed in the terminal context menu.
    pub(crate) const ALL: &'static [(Self, &'static str)] = &[
        (Self::Copy, "复制"),
        (Self::Paste, "粘贴"),
        (Self::SelectAll, "全选"),
        (Self::Find, "查找 (Ctrl+F)"),
        (Self::Clear, "清空输出"),
        (Self::SplitHorizontal, "水平分屏"),
        (Self::SplitVertical, "垂直分屏"),
        (Self::SwitchProfile, "切换 Shell Profile"),
        (Self::MoveToBottom, "移至底部"),
        (Self::MoveToRight, "移至右侧"),
        (Self::MoveToEditor, "移至编辑器"),
        (Self::KillSession, "终止会话"),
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
        for (idx, (_, label)) in TerminalContextAction::ALL.iter().enumerate() {
            text_button(
                writer,
                root.child(idx as u64 + 1),
                context.styles.shell.controls.button,
                label,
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
