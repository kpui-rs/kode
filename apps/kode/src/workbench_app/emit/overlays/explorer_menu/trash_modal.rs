// @author kongweiguang
#![deny(unsafe_code)]

//! Single/multi-select Recycle Bin and permanent-delete confirmation dialogs for Explorer.

use kode_core::i18n::ArgValue;
use kpui::prelude::SlotWriter;
use super::super::modal_kit::{ModalButtonSpec, ModalShellSpec, emit_footer_buttons, emit_modal_shell};
use crate::workbench_app::emit::common::{RenderContext, command_action, key};
use crate::workbench_app::emit::statusbar::actions::StatusbarMsg;
use crate::workbench_app::emit::statusbar::pickers::PermanentDeleteConfirmState;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Maximum number of selected leaf names previewed directly in the batch delete modal.
const MAX_BATCH_PREVIEW_NAMES: usize = 3;

/// Formats `(title, preview_line)` for single or multi-select Recycle Bin confirmation.
#[must_use]
pub(super) fn format_trash_confirm_copy(
    path: &str,
    is_dir: bool,
    batch: &[String],
) -> (String, Option<String>) {
    if batch.len() > 1 {
        let title = tr_args(
            "explorer-trash-confirm-batch-msg",
            &[("count", ArgValue::Int(batch.len() as i64))],
        );
        let preview_names: Vec<&str> = batch
            .iter()
            .take(MAX_BATCH_PREVIEW_NAMES)
            .map(|item| {
                item.trim_end_matches(['/', '\\'])
                    .rsplit(['/', '\\'])
                    .next()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(item.as_str())
            })
            .collect();
        let mut preview = preview_names.join(", ");
        let extra = batch.len().saturating_sub(MAX_BATCH_PREVIEW_NAMES);
        if extra > 0 {
            let more = tr_args(
                "explorer-trash-confirm-batch-more",
                &[("count", ArgValue::Int(extra as i64))],
            );
            preview.push_str(", ");
            preview.push_str(&more);
        }
        return (title, Some(preview));
    }
    let kind = tr(if is_dir {
        "explorer-trash-kind-dir"
    } else {
        "explorer-trash-kind-file"
    });
    let title = tr_args(
        "explorer-trash-confirm-msg",
        &[
            ("label", ArgValue::Str(&kind)),
            ("path", ArgValue::Str(path)),
        ],
    );
    (title, None)
}

/// Emits the explicit OS Recycle Bin confirmation dialog (never silent hard-delete).
pub(super) fn emit_trash_confirm_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    path: &str,
    is_dir: bool,
) {
    let batch = crate::workbench_app::emit::project::explorer::snapshot_trash_batch();
    let (title, preview) = format_trash_confirm_copy(path, is_dir, &batch);
    let safe_note = tr("explorer-trash-safe-note");
    let scrim = key("kode/explorer_trash/scrim");
    let card = key("kode/explorer_trash/card");
    let cancel = command_action(context, Command::ExplorerTrashCancel);
    let spec = ModalShellSpec::standard(context, scrim, card, cancel, Some(&title));
    emit_modal_shell(writer, context, spec, |writer| {
        writer.text_styled(card.child(1), context.styles.text.title, &title);
        if let Some(ref preview_line) = preview {
            writer.text_styled(card.child(6), context.styles.text.body, preview_line);
        }
        writer.text_styled(card.child(2), context.styles.text.dim, &safe_note);
        let cancel_lbl = tr("common-cancel");
        let trash_lbl = tr("explorer-menu-trash");
        let buttons = [
            ModalButtonSpec::new(
                card.child(4),
                &cancel_lbl,
                context.styles.shell.controls.button,
                context.styles.text.muted,
                cancel,
            ),
            ModalButtonSpec::new(
                card.child(5),
                &trash_lbl,
                context.styles.shell.controls.button_for(&trash_lbl, true),
                context.styles.text.white,
                command_action(context, Command::ExplorerTrashConfirm),
            ),
        ];
        emit_footer_buttons(writer, context, card.child(3), None, &buttons);
    });
}

/// Emits the second-stage permanent delete confirmation modal when Recycle Bin is unavailable.
///
/// Default focus is strictly placed on Cancel so accidental Enter never causes irreversible loss.
pub(super) fn emit_permanent_delete_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pending: &PermanentDeleteConfirmState,
) {
    let kind = tr(if pending.is_dir {
        "explorer-trash-kind-dir"
    } else {
        "explorer-trash-kind-file"
    });
    let title = tr_args(
        "explorer-permanent-delete-title",
        &[
            ("label", ArgValue::Str(&kind)),
            ("path", ArgValue::Str(pending.path.as_str())),
        ],
    );
    let warning = tr("explorer-permanent-delete-warning");
    let focused_cancel = pending.focused_cancel;
    let sb = &context.routes.statusbar;
    let scrim = key("kode/explorer_permanent_delete/scrim");
    let card = key("kode/explorer_permanent_delete/card");
    let cancel_action = sb.bind(StatusbarMsg::PermanentDeleteCancel.encode());
    let spec = ModalShellSpec::standard(context, scrim, card, cancel_action, Some(&title))
        .with_card_noop(sb.bind(StatusbarMsg::Noop.encode()));
    emit_modal_shell(writer, context, spec, |writer| {
        writer.text_styled(card.child(1), context.styles.text.title, &title);
        writer.text_styled(card.child(2), context.styles.text.dim, &warning);
        let cancel_lbl = tr("common-cancel");
        let delete_lbl = tr("explorer-permanent-delete-action");
        let buttons = [
            ModalButtonSpec::new(
                card.child(4),
                &cancel_lbl,
                context.styles.shell.controls.button_for(&cancel_lbl, focused_cancel),
                if focused_cancel { context.styles.text.white } else { context.styles.text.muted },
                cancel_action,
            ),
            ModalButtonSpec::new(
                card.child(5),
                &delete_lbl,
                context.styles.shell.controls.button_for(&delete_lbl, !focused_cancel),
                if focused_cancel { context.styles.text.body } else { context.styles.text.white },
                sb.bind(StatusbarMsg::PermanentDeleteConfirm.encode()),
            ),
        ];
        emit_footer_buttons(writer, context, card.child(3), None, &buttons);
    });
}
