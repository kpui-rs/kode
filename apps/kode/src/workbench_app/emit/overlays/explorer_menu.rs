// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored Explorer right-click menu plus inline Rename (`F2`) and Trash confirmation modals.

use kpui::prelude::{NodeKey, Size, SlotWriter};

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, key, text_button};
use super::super::statusbar::actions::StatusbarMsg;
use super::context_menu::{
    AnchorSlot, ContextMenuItem, emit_anchored_popup, emit_menu_items, solve_anchor_point,
};
use crate::explorer::ops::{EXPLORER_CONTEXT_MENU, ExplorerMenuAction};
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::messages::Command;

/// Fallback anchor used only when a context menu is opened without a recorded pointer position.
const FALLBACK_MENU_ANCHOR: (f32, f32) = (220.0, 74.0);

/// Estimated Explorer menu card height (12 rows + 4 separators + padding) for viewport flip.
const EXPLORER_MENU_EST_HEIGHT_PX: f32 = 340.0;

/// Resolves the logical origin for the currently open Explorer menu target.
fn resolve_menu_anchor(context: &RenderContext<'_>) -> (f32, f32) {
    context
        .shell
        .w6
        .explorer_menu_anchor
        .or_else(|| context.shell.w6.last_pointer_pos.map(|p| (p.x.0, p.y.0)))
        .unwrap_or(FALLBACK_MENU_ANCHOR)
}

/// Logical action groups separated by horizontal dividers in the Explorer context menu.
const MENU_GROUPS: &[&[ExplorerMenuAction]] = &[
    &[ExplorerMenuAction::NewFile, ExplorerMenuAction::NewFolder],
    &[
        ExplorerMenuAction::RevealInFileManager,
        ExplorerMenuAction::OpenInTerminal,
    ],
    &[
        ExplorerMenuAction::Cut,
        ExplorerMenuAction::Copy,
        ExplorerMenuAction::Paste,
    ],
    &[
        ExplorerMenuAction::CopyPath,
        ExplorerMenuAction::CopyRelativePath,
        ExplorerMenuAction::CopyAsPrompt,
    ],
    &[ExplorerMenuAction::Rename, ExplorerMenuAction::Trash],
];

/// Emits Explorer context menu, inline Rename prompt, or Trash confirmation modal when active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if let Some((original, draft)) = context.shell.w6.explorer_rename_prompt.as_ref() {
        emit_rename_modal(writer, context, original, draft);
        return;
    }
    if let Some(pending) = context
        .shell
        .statusbar_picker
        .permanent_delete_confirm
        .as_ref()
    {
        emit_permanent_delete_modal(writer, context, pending);
        return;
    }
    if let Some((path, is_dir)) = context.shell.w6.explorer_trash_confirm.as_ref() {
        emit_trash_confirm_modal(writer, context, path, *is_dir);
        return;
    }
    let Some(_target) = context.shell.w6.explorer_menu_target.as_deref() else {
        return;
    };
    let (x, y) = resolve_menu_anchor(context);
    let anchor_rect = kpui::prelude::Rect {
        origin: kpui::prelude::Point::new(kpui::prelude::Px(x), kpui::prelude::Px(y)),
        size: Size::new(kpui::prelude::Px(0.0), kpui::prelude::Px(0.0)),
    };
    let offset = solve_anchor_point(
        anchor_rect,
        Size::new(
            tokens::MENU_MAX_W,
            kpui::prelude::Px(EXPLORER_MENU_EST_HEIGHT_PX),
        ),
        context.viewport,
        context.shell.scale_factor,
    );
    let scrim = key("kode/explorer_menu/scrim");
    let menu = key("kode/explorer_menu/menu");
    let slot = AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.menu,
        offset,
    };
    let dismiss = command_action(context, Command::CloseOverlays);
    emit_anchored_popup(writer, context, scrim, menu, slot, dismiss, |writer| {
        emit_items(writer, context, menu);
    });
}

/// Emits all Explorer context menu entries organized into logical groups with dividers.
fn emit_items(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    for (group_idx, actions) in MENU_GROUPS.iter().enumerate() {
        if group_idx > 0 {
            writer.begin_container(
                menu.child(200 + group_idx as u64),
                context.styles.shell.controls.menu_separator,
            );
            writer.end();
        }
        let labels: Vec<String> = actions
            .iter()
            .filter_map(|action| {
                EXPLORER_CONTEXT_MENU
                    .iter()
                    .find(|desc| desc.action == *action)
                    .map(|desc| crate::workbench_app::i18n::tr(desc.label))
            })
            .collect();
        let items: Vec<ContextMenuItem<'_>> = actions
            .iter()
            .filter_map(|action| {
                EXPLORER_CONTEXT_MENU
                    .iter()
                    .find(|desc| desc.action == *action)
            })
            .zip(labels.iter())
            .map(|(desc, label)| {
                let bound = context.routes.explorer_menu_action.bind(desc.action as u64);
                ContextMenuItem::new(
                    icon_for_action(desc.action),
                    label.as_str(),
                    desc.shortcut,
                    bound,
                )
            })
            .collect();
        emit_menu_items(writer, context, menu.child(100 + group_idx as u64), &items);
    }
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

/// Emits the E0-009 second-stage permanent delete confirmation modal when Recycle Bin is unavailable.
///
/// Default focus is strictly placed on Cancel so accidental Enter never causes irreversible loss.
fn emit_permanent_delete_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pending: &super::super::statusbar::pickers::PermanentDeleteConfirmState,
) {
    let path = pending.path.as_str();
    let is_dir = pending.is_dir;
    let focused_cancel = pending.focused_cancel;
    let sb = &context.routes.statusbar;
    let scrim = key("kode/explorer_permanent_delete/scrim");
    let card = key("kode/explorer_permanent_delete/card");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(sb.bind(StatusbarMsg::PermanentDeleteCancel.encode()));
    writer.begin_container(card, context.styles.shell.controls.dialog);
    writer.on_click(sb.bind(StatusbarMsg::Noop.encode()));
    let kind = if is_dir { "folder" } else { "file" };
    let title = format!("Permanently delete {kind} \"{path}\"?");
    let warning = "Recycle Bin is unavailable on this volume. Deleting permanently cannot be undone.";
    writer.text_styled(card.child(1), context.styles.text.title, &title);
    writer.text_styled(card.child(2), context.styles.text.dim, warning);
    writer.container(card.child(3), context.styles.shell.frame.fit_row, |writer| {
        let cancel_lbl = crate::workbench_app::i18n::tr("common-cancel");
        let delete_lbl = "Permanently Delete";
        text_button(
            writer,
            card.child(4),
            context
                .styles
                .shell
                .controls
                .button_for(&cancel_lbl, focused_cancel),
            &cancel_lbl,
            if focused_cancel {
                context.styles.text.white
            } else {
                context.styles.text.muted
            },
            sb.bind(StatusbarMsg::PermanentDeleteCancel.encode()),
        );
        text_button(
            writer,
            card.child(5),
            context
                .styles
                .shell
                .controls
                .button_for(delete_lbl, !focused_cancel),
            delete_lbl,
            if focused_cancel {
                context.styles.text.body
            } else {
                context.styles.text.white
            },
            sb.bind(StatusbarMsg::PermanentDeleteConfirm.encode()),
        );
    });
    writer.end();
    writer.end();
}

/// Maps each Explorer context menu action to a crisp semantic icon (zero `File` fallbacks).
const fn icon_for_action(action: ExplorerMenuAction) -> KodeIcon {
    match action {
        ExplorerMenuAction::NewFile => KodeIcon::NewFile,
        ExplorerMenuAction::NewFolder => KodeIcon::NewFolder,
        ExplorerMenuAction::RevealInFileManager => KodeIcon::FolderOpen,
        ExplorerMenuAction::OpenInTerminal => KodeIcon::Terminal,
        ExplorerMenuAction::Cut => KodeIcon::Cut,
        ExplorerMenuAction::Copy => KodeIcon::Copy,
        ExplorerMenuAction::Paste => KodeIcon::Paste,
        ExplorerMenuAction::CopyPath => KodeIcon::CopyPath,
        ExplorerMenuAction::CopyRelativePath => KodeIcon::ListFlat,
        ExplorerMenuAction::CopyAsPrompt => KodeIcon::Code,
        ExplorerMenuAction::Rename => KodeIcon::Rename,
        ExplorerMenuAction::Trash => KodeIcon::Trash,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_menu_maps_every_action_without_generic_file_fallback() {
        for desc in EXPLORER_CONTEXT_MENU {
            let icon = icon_for_action(desc.action);
            assert_ne!(
                icon,
                KodeIcon::File,
                "{:?} must use a dedicated action icon",
                desc.action
            );
        }
        let total: usize = MENU_GROUPS.iter().map(|group| group.len()).sum();
        assert_eq!(total, EXPLORER_CONTEXT_MENU.len());
    }

    #[test]
    fn explorer_menu_anchor_defaults_without_recorded_pointer() {
        let state = crate::workbench_app::shell_state::Wave6ShellState::default();
        assert_eq!(state.explorer_menu_anchor, None);
    }
}
