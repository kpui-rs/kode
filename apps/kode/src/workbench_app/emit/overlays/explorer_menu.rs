// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored Explorer right-click menu plus inline Rename (`F2`) and Trash confirmation modals.

use kpui::prelude::{NodeKey, SlotWriter};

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

/// Emits all 12 ordered Explorer context menu entries with crisp icons and shortcut labels.
fn emit_items(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    let labels: Vec<String> = EXPLORER_CONTEXT_MENU
        .iter()
        .map(|desc| crate::workbench_app::i18n::tr(desc.label))
        .collect();
    let items: Vec<ContextMenuItem<'_>> = EXPLORER_CONTEXT_MENU
        .iter()
        .zip(labels.iter())
        .map(|(desc, label)| {
            let action = context.routes.explorer_menu_action.bind(desc.action as u64);
            if desc.action == ExplorerMenuAction::OpenInTerminal {
                ContextMenuItem::from_source(
                    KodeIcon::Terminal.source(),
                    label.as_str(),
                    desc.shortcut,
                    action,
                )
            } else {
                ContextMenuItem::new(icon_for_action(desc.action), label.as_str(), desc.shortcut, action)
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
    let title = crate::workbench_app::i18n::tr_args(
        "explorer-rename-title",
        &[("name", kode_core::i18n::ArgValue::Str(original))],
    );
    writer.text_styled(card.child(1), context.styles.text.title, &title);
    writer.container(card.child(2), context.styles.shell.dock.input, |writer| {
        writer.text_styled(card.child(3), context.styles.text.body, draft);
    });
    writer.container(
        card.child(4),
        context.styles.shell.frame.fit_row,
        |writer| {
            let cancel_lbl = crate::workbench_app::i18n::tr("common-cancel");
            let ok_lbl = crate::workbench_app::i18n::tr("common-ok");
            text_button(
                writer,
                card.child(5),
                context.styles.shell.controls.button,
                &cancel_lbl,
                context.styles.text.muted,
                command_action(context, Command::ExplorerRenameCancel),
            );
            text_button(
                writer,
                card.child(6),
                context.styles.shell.controls.button_for(&ok_lbl, true),
                &ok_lbl,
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
    let kind = crate::workbench_app::i18n::tr(if is_dir {
        "explorer-trash-kind-dir"
    } else {
        "explorer-trash-kind-file"
    });
    let msg = crate::workbench_app::i18n::tr_args(
        "explorer-trash-confirm-msg",
        &[
            ("label", kode_core::i18n::ArgValue::Str(&kind)),
            ("path", kode_core::i18n::ArgValue::Str(path)),
        ],
    );
    let safe_note = crate::workbench_app::i18n::tr("explorer-trash-safe-note");
    writer.text_styled(card.child(1), context.styles.text.title, &msg);
    writer.text_styled(card.child(2), context.styles.text.dim, &safe_note);
    writer.container(
        card.child(3),
        context.styles.shell.frame.fit_row,
        |writer| {
            let cancel_lbl = crate::workbench_app::i18n::tr("common-cancel");
            let trash_lbl = crate::workbench_app::i18n::tr("explorer-menu-trash");
            text_button(
                writer,
                card.child(4),
                context.styles.shell.controls.button,
                &cancel_lbl,
                context.styles.text.muted,
                command_action(context, Command::ExplorerTrashCancel),
            );
            text_button(
                writer,
                card.child(5),
                context.styles.shell.controls.button_for(&trash_lbl, true),
                &trash_lbl,
                context.styles.text.white,
                command_action(context, Command::ExplorerTrashConfirm),
            );
        },
    );
    writer.end();
    writer.end();
}

/// Maps each Explorer context menu action to a crisp semantic icon.
const fn icon_for_action(action: ExplorerMenuAction) -> KodeIcon {
    match action {
        ExplorerMenuAction::NewFile => KodeIcon::NewFile,
        ExplorerMenuAction::NewFolder => KodeIcon::NewFolder,
        ExplorerMenuAction::Rename => KodeIcon::File,
        ExplorerMenuAction::Trash => KodeIcon::Trash,
        ExplorerMenuAction::Cut | ExplorerMenuAction::Copy | ExplorerMenuAction::Paste => {
            KodeIcon::File
        }
        ExplorerMenuAction::CopyPath
        | ExplorerMenuAction::CopyRelativePath
        | ExplorerMenuAction::CopyAsPrompt => KodeIcon::File,
        ExplorerMenuAction::OpenInTerminal => KodeIcon::File,
        ExplorerMenuAction::RevealInFileManager => KodeIcon::FolderOpen,
    }
}
