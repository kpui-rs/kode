// @author kongweiguang
#![deny(unsafe_code)]

//! Single/multi-select Recycle Bin and permanent-delete confirmation dialogs for Explorer.

use kode_core::i18n::ArgValue;
use kpui::prelude::{SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, command_action, key, text_button};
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
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::super::mark_scrim_a11y(writer);
    writer.on_click(command_action(context, Command::ExplorerTrashCancel));
    writer.begin_container(card, context.styles.shell.controls.dialog);
    writer.a11y(SemanticRole::Dialog, &title);
    writer.on_click(command_action(context, Command::Noop));
    writer.text_styled(card.child(1), context.styles.text.title, &title);
    if let Some(ref preview_line) = preview {
        writer.text_styled(card.child(6), context.styles.text.body, preview_line);
    }
    writer.text_styled(card.child(2), context.styles.text.dim, &safe_note);
    writer.container(
        card.child(3),
        context.styles.shell.frame.fit_row,
        |writer| {
            let cancel_lbl = tr("common-cancel");
            let trash_lbl = tr("explorer-menu-trash");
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
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::super::mark_scrim_a11y(writer);
    writer.on_click(sb.bind(StatusbarMsg::PermanentDeleteCancel.encode()));
    writer.begin_container(card, context.styles.shell.controls.dialog);
    writer.a11y(SemanticRole::Dialog, &title);
    writer.on_click(sb.bind(StatusbarMsg::Noop.encode()));
    writer.text_styled(card.child(1), context.styles.text.title, &title);
    writer.text_styled(card.child(2), context.styles.text.dim, &warning);
    writer.container(card.child(3), context.styles.shell.frame.fit_row, |writer| {
        let cancel_lbl = tr("common-cancel");
        let delete_lbl = tr("explorer-permanent-delete-action");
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
                .button_for(&delete_lbl, !focused_cancel),
            &delete_lbl,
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
