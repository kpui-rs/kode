// @author kongweiguang

//! Native in-window close confirmation for all four veto blocker categories.

use kpui::prelude::SlotWriter;

use super::super::common::{RenderContext, command_action, key, text_button};
use super::super::statusbar::actions::StatusbarMsg;
use crate::workbench_app::i18n::{self, tr};
use crate::workbench_app::messages::Command;
use kode_core::i18n::ArgValue;

/// Emits the active external-conflict banner (E0-003) and retained close report without
/// destroying buffers or terminal sessions.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_external_conflict_banner(writer, context);
    let Some(close) = &context.view.close else {
        return;
    };
    let scrim = key("kode/close/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(command_action(context, Command::Noop));
    let dialog = key("kode/close/dialog");
    writer.begin_container(dialog, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let title = tr("common-close-confirm-title");
    let body = tr("common-close-confirm-body");
    writer.text_styled(dialog.child(1), context.styles.text.title, &title);
    writer.text_styled(dialog.child(2), context.styles.text.muted, &body);
    for (index, category) in close.categories.iter().enumerate() {
        let node = dialog.child(10 + index as u64);
        writer.container(node, context.styles.shell.dock.body, |writer| {
            let heading = i18n::tr_args(
                "common-close-category-count",
                &[
                    ("label", ArgValue::Str(&category.label)),
                    ("count", ArgValue::Int(category.count as i64)),
                ],
            );
            writer.text_styled(node.child(1), context.styles.text.body, &heading);
            if category.details.is_empty() {
                let none = tr("common-none");
                writer.text_styled(node.child(2), context.styles.text.dim, &none);
            }
            for (detail_index, detail) in category.details.iter().enumerate() {
                writer.text_styled(
                    node.child(3 + detail_index as u64),
                    context.styles.text.dim,
                    detail,
                );
            }
        });
    }
    emit_actions(writer, context, close, dialog);
    writer.end();
    writer.end();
}

/// Emits the close actions (Save & Close, Don't Save when savable, or Discard/Confirm) and Cancel.
fn emit_actions(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    close: &crate::workbench_app::model::CloseView,
    dialog: kpui::prelude::NodeKey,
) {
    let show_dont_save = close.has_dirty_documents && !close.has_unsavable_dirty;
    let (primary_key, primary_command) = if close.has_dirty_documents && close.has_unsavable_dirty {
        ("common-close-discard", Command::DiscardAndApproveClose)
    } else if close.has_dirty_documents {
        ("common-close-save", Command::SaveAndApproveClose)
    } else {
        ("common-close-confirm", Command::SaveAndApproveClose)
    };
    let primary_label = tr(primary_key);
    let dont_save_label = tr("common-close-dont-save");
    let cancel_label = tr("common-cancel");
    writer.container(
        dialog.child(30),
        context.styles.shell.frame.fit_row,
        |writer| {
            text_button(
                writer,
                dialog.child(31),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&primary_label, true),
                &primary_label,
                context.styles.text.white,
                command_action(context, primary_command),
            );
            if show_dont_save {
                text_button(
                    writer,
                    dialog.child(33),
                    context
                        .styles
                        .shell
                        .controls
                        .button_for(&dont_save_label, false),
                    &dont_save_label,
                    context.styles.text.body,
                    command_action(context, Command::DiscardAndApproveClose),
                );
            }
            text_button(
                writer,
                dialog.child(32),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&cancel_label, false),
                &cancel_label,
                context.styles.text.body,
                command_action(context, Command::CloseVetoCancel),
            );
        },
    );
}

/// Emits the high-visibility E0-003 external modification conflict banner with all 4 actions:
/// Compare (Disk vs Local diff), Reload from Disk, Keep Mine (overwrite), and Save As.
fn emit_external_conflict_banner(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(banner) = context.shell.statusbar_picker.conflict_banner.as_ref() else {
        return;
    };
    let card = key("kode/external_conflict/banner");
    let sb = &context.routes.statusbar;
    let delta_text = if banner.byte_delta > 0 {
        format!("+{} B", banner.byte_delta)
    } else if banner.byte_delta < 0 {
        format!("{} B", banner.byte_delta)
    } else {
        "0 B".to_string()
    };
    let title = format!("External Change Conflict: {}", banner.display_name);
    let detail = format!(
        "File changed on disk ({} B on disk vs {} B local, delta {delta_text}). Choose an action:",
        banner.disk_bytes, banner.local_bytes
    );
    let x = ((context.viewport.width.0 - 540.0) * 0.5).max(12.0);
    let y = 44.0_f32;
    writer.begin_container(card, context.styles.shell.controls.dialog);
    kpui::kit::Anchored::apply_offset(writer, x, y);
    writer.on_click(sb.bind(StatusbarMsg::Noop.encode()));
    writer.text_styled(card.child(1), context.styles.text.title, &title);
    writer.text_styled(card.child(2), context.styles.text.muted, &detail);
    writer.container(card.child(3), context.styles.shell.frame.fit_row, |writer| {
        text_button(
            writer,
            card.child(10),
            context.styles.shell.controls.button_for("Compare", true),
            "Compare",
            context.styles.text.white,
            sb.bind(StatusbarMsg::ConflictCompare.encode()),
        );
        text_button(
            writer,
            card.child(11),
            context.styles.shell.controls.button_for("Reload from Disk", false),
            "Reload from Disk",
            context.styles.text.body,
            sb.bind(StatusbarMsg::ConflictReloadDisk.encode()),
        );
        text_button(
            writer,
            card.child(12),
            context.styles.shell.controls.button_for("Keep Mine", false),
            "Keep Mine",
            context.styles.text.body,
            sb.bind(StatusbarMsg::ConflictKeepMine.encode()),
        );
        text_button(
            writer,
            card.child(13),
            context.styles.shell.controls.button_for("Save As", false),
            "Save As",
            context.styles.text.body,
            sb.bind(StatusbarMsg::ConflictSaveAs.encode()),
        );
        text_button(
            writer,
            card.child(14),
            context.styles.shell.controls.button,
            "Later",
            context.styles.text.muted,
            sb.bind(StatusbarMsg::ConflictDismiss.encode()),
        );
    });
    writer.end();
}
