// @author kongweiguang

//! Inline naming dialog for creating files or folders before filesystem mutation.

use kpui::prelude::SlotWriter;

use super::super::common::{RenderContext, command_action, key, text_button};
use crate::workbench_app::i18n::{self, tr};
use crate::workbench_app::messages::Command;
use kode_core::i18n::ArgValue;

/// Emits the New File / New Folder naming modal when a prompt is active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(prompt) = &context.shell.new_entry_prompt else {
        return;
    };
    let scrim = key("kode/prompt/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(command_action(context, Command::CancelNewEntry));
    let dialog = key("kode/prompt/dialog");
    writer.begin_container(dialog, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let title = tr(if prompt.is_dir {
        "explorer-header-new-folder"
    } else {
        "explorer-header-new-file"
    });
    writer.text_styled(dialog.child(1), context.styles.text.title, &title);
    let parent_label = if prompt.base_dir.is_empty() {
        tr("common-location-root")
    } else {
        i18n::tr_args("common-location-dir", &[("dir", ArgValue::Str(&prompt.base_dir))])
    };
    writer.text_styled(dialog.child(2), context.styles.text.muted, &parent_label);
    writer.container(dialog.child(3), context.styles.shell.dock.input, |writer| {
        if prompt.input.is_empty() {
            let hint = tr(if prompt.is_dir {
                "common-hint-folder"
            } else {
                "common-hint-file"
            });
            writer.text_styled(dialog.child(4), context.styles.text.dim, &hint);
        } else {
            writer.text_styled(dialog.child(4), context.styles.text.body, &prompt.input);
        }
    });
    if let Some(error) = &prompt.error {
        writer.text_styled(dialog.child(5), context.styles.text.error, error);
    }
    writer.container(
        dialog.child(6),
        context.styles.shell.frame.fit_row,
        |writer| {
            let confirm_label = tr("common-create");
            text_button(
                writer,
                dialog.child(7),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&confirm_label, true),
                &confirm_label,
                context.styles.text.white,
                command_action(context, Command::ConfirmNewEntry),
            );
            let cancel_label = tr("common-cancel");
            text_button(
                writer,
                dialog.child(8),
                context
                    .styles
                    .shell
                    .controls
                    .button_for(&cancel_label, false),
                &cancel_label,
                context.styles.text.body,
                command_action(context, Command::CancelNewEntry),
            );
        },
    );
    writer.end();
    writer.end();
}
