// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored Explorer right-click menu plus inline Rename (`F2`) and Trash confirmation modals.

use kpui::prelude::{IconId, NodeKey, SlotWriter};

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, key, text_button};
use super::context_menu::{AnchorSlot, ContextMenuItem, emit_anchored_popup, emit_menu_items};
use crate::explorer::ops::{EXPLORER_CONTEXT_MENU, ExplorerMenuAction};
use crate::workbench_app::messages::Command;

/// Emits Explorer context menu, inline Rename prompt, or Trash confirmation modal when active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if let Some((original, draft)) = context.shell.w6.explorer_rename_prompt.as_ref() {
        emit_rename_modal(writer, context, original, draft);
        return;
    }
    if let Some((path, is_dir)) = context.shell.w6.explorer_trash_confirm.as_ref() {
        emit_trash_confirm_modal(writer, context, path, *is_dir);
        return;
    }
    if context.shell.w6.explorer_menu_target.is_none() {
        return;
    }
    let scrim = key("kode/explorer_menu/scrim");
    let menu = key("kode/explorer_menu/menu");
    let slot = AnchorSlot::LeftCard(context.styles.shell.controls.popup_anchor_explorer);
    let dismiss = command_action(context, Command::CloseOverlays);
    emit_anchored_popup(writer, context, scrim, menu, slot, dismiss, |writer| {
        emit_items(writer, context, menu);
    });
}

/// Emits all 11 ordered Explorer context menu entries with crisp icons and shortcut labels.
fn emit_items(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let items: Vec<ContextMenuItem<'_>> = EXPLORER_CONTEXT_MENU
        .iter()
        .map(|desc| {
            let action = context.routes.explorer_menu_action.bind(desc.action as u64);
            if desc.action == ExplorerMenuAction::OpenInTerminal {
                ContextMenuItem::from_source(
                    KodeIcon::Terminal.source(),
                    desc.label,
                    desc.shortcut,
                    action,
                )
            } else {
                ContextMenuItem::new(icon_for_action(desc.action), desc.label, desc.shortcut, action)
            }
        })
        .collect();
    emit_menu_items(writer, context, menu, &items);
}

/// Emits the inline `F2` rename dialog with live draft name and Confirm/Cancel actions.
fn emit_rename_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    original: &str,
    draft: &str,
) {
    let scrim = key("kode/explorer_rename/scrim");
    let card = key("kode/explorer_rename/card");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(command_action(context, Command::ExplorerRenameCancel));
    writer.begin_container(card, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let title = format!("重命名：{original}");
    writer.text_styled(card.child(1), context.styles.text.title, &title);
    writer.container(card.child(2), context.styles.shell.dock.input, |writer| {
        writer.text_styled(card.child(3), context.styles.text.body, draft);
    });
    writer.container(
        card.child(4),
        context.styles.shell.frame.fit_row,
        |writer| {
            text_button(
                writer,
                card.child(5),
                context.styles.shell.controls.button,
                "取消",
                context.styles.text.muted,
                command_action(context, Command::ExplorerRenameCancel),
            );
            text_button(
                writer,
                card.child(6),
                context.styles.shell.controls.button_for("确定", true),
                "确定",
                context.styles.text.white,
                command_action(context, Command::ExplorerRenameConfirm),
            );
        },
    );
    writer.end();
    writer.end();
}

/// Emits the explicit OS Recycle Bin confirmation dialog (never silent hard-delete).
fn emit_trash_confirm_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    path: &str,
    is_dir: bool,
) {
    let scrim = key("kode/explorer_trash/scrim");
    let card = key("kode/explorer_trash/card");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(command_action(context, Command::ExplorerTrashCancel));
    writer.begin_container(card, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let kind = if is_dir { "文件夹" } else { "文件" };
    let msg = format!("确认将{kind}「{path}」移至回收站？");
    writer.text_styled(card.child(1), context.styles.text.title, &msg);
    writer.text_static(
        card.child(2),
        context.styles.text.dim,
        "若系统回收站不可用，Kode 将保留原文件而不会永久删除。",
    );
    writer.container(
        card.child(3),
        context.styles.shell.frame.fit_row,
        |writer| {
            text_button(
                writer,
                card.child(4),
                context.styles.shell.controls.button,
                "取消",
                context.styles.text.muted,
                command_action(context, Command::ExplorerTrashCancel),
            );
            text_button(
                writer,
                card.child(5),
                context.styles.shell.controls.button_for("移至回收站", true),
                "移至回收站",
                context.styles.text.white,
                command_action(context, Command::ExplorerTrashConfirm),
            );
        },
    );
    writer.end();
    writer.end();
}

/// Maps each Explorer context menu action to a crisp semantic icon.
const fn icon_for_action(action: ExplorerMenuAction) -> IconId {
    match action {
        ExplorerMenuAction::NewFile => IconId::NewFile,
        ExplorerMenuAction::NewFolder => IconId::NewFolder,
        ExplorerMenuAction::Rename => IconId::File,
        ExplorerMenuAction::Trash => IconId::Trash,
        ExplorerMenuAction::Cut | ExplorerMenuAction::Copy | ExplorerMenuAction::Paste => {
            IconId::File
        }
        ExplorerMenuAction::CopyPath
        | ExplorerMenuAction::CopyRelativePath
        | ExplorerMenuAction::CopyAsPrompt => IconId::File,
        ExplorerMenuAction::OpenInTerminal => IconId::File,
        ExplorerMenuAction::RevealInFileManager => IconId::FolderOpen,
    }
}
