// @author kongweiguang
#![deny(unsafe_code)]

//! Centered `KeyChordRecorder` modal with conflict, replace, cancel, and clear affordances.

use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, SlotWriter};

use super::super::super::common::{RenderContext, command_action, key, spacer};
use super::keymap_reserved;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::settings_draft;
use crate::workbench_app::picker::{KeyChordRecorderState, RECORDER_MODAL_W_PX};

/// Emits the centered recorder modal above Settings and binds Cancel, Clear, and Save/Replace.
#[allow(
    clippy::too_many_lines,
    reason = "One modal composes its prompt, warning, hint, and action rows sequentially"
)]
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &KeyChordRecorderState,
    on_confirm: Option<BoundAction>,
    on_cancel: Option<BoundAction>,
) {
    if !state.active {
        return;
    }
    let scrim = key("kode/keymap_recorder/scrim");
    let modal = key("kode/keymap_recorder/modal");
    let styles = &context.styles.shell.git_diff;
    let cancel = on_cancel.unwrap_or_else(|| command_action(context, Command::CloseOverlays));
    let chord = state.chord_string();
    let reserved = keymap_reserved::reserved_chord_label(&chord);
    let warning = reserved
        .map(keymap_reserved::conflict_warning)
        .or_else(|| state.conflict_warning.clone());
    let replacing = warning.is_some() && reserved.is_none();
    let is_reserved = reserved.is_some();

    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::super::mark_scrim_a11y(writer);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(cancel);
    writer.begin_container(modal, context.styles.shell.controls.dialog);
    if let Ok(ov) = LayoutOverride::new_checked(
        RECORDER_MODAL_W_PX,
        0.0,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W,
    ) {
        writer.set_layout_override(ov);
    }
    writer.on_click(command_action(context, Command::Noop));

    let heading = tr_args(
        "common-keymap-record-title",
        &[("id", kode_core::i18n::ArgValue::Str(&state.action_id))],
    );
    writer.text_styled(modal.child(1), context.styles.text.title, &heading);

    let chord_label = if state.strokes.is_empty() {
        tr("common-keymap-record-prompt")
    } else {
        chord.clone()
    };
    writer.container(modal.child(2), context.styles.shell.dock.input, |writer| {
        writer.text_styled(
            modal.child(2).child(1),
            context.styles.text.accent,
            &chord_label,
        );
    });

    if let Some(warning) = warning.as_deref() {
        writer.text_styled(modal.child(3), context.styles.text.warn, warning);
    }
    writer.container(
        modal.child(5),
        context.styles.shell.frame.fit_row,
        |writer| {
            writer.text_styled(
                modal.child(5).child(1),
                context.styles.text.dim,
                &tr("common-keymap-record-hints"),
            );
            writer.text_styled(
                modal.child(5).child(2),
                context.styles.text.dim,
                keymap_reserved::reserved_chord_hint(),
            );
        },
    );

    writer.container(
        modal.child(4),
        context.styles.shell.frame.fit_row,
        |writer| {
            spacer(writer, context, modal.child(4).child(1));
            let cancel_btn = modal.child(4).child(2);
            writer.begin_container(cancel_btn, styles.log_chip);
            writer.on_click(cancel);
            writer.text_styled(
                cancel_btn.child(1),
                context.styles.text.body,
                &tr("common-cancel"),
            );
            writer.end();

            let clear_btn = modal.child(4).child(3);
            writer.begin_container(clear_btn, styles.log_chip);
            writer.on_click(
                context
                    .routes
                    .settings_h3
                    .bind(settings_draft::CLEAR_RECORDER_BINDING),
            );
            let clear_lbl = tr("common-output-clear");
            writer.a11y(kpui::prelude::SemanticRole::Button, &clear_lbl);
            writer.text_styled(clear_btn.child(1), context.styles.text.body, &clear_lbl);
            writer.end();

            let save_btn = modal.child(4).child(4);
            writer.begin_container(
                save_btn,
                if is_reserved {
                    styles.log_chip
                } else {
                    styles.log_chip_active
                },
            );
            if is_reserved {
                writer.text_styled(
                    save_btn.child(1),
                    context.styles.text.dim,
                    &tr("common-save"),
                );
            } else {
                if let Some(save) = on_confirm {
                    writer.on_click(save);
                }
                let label = if replacing {
                    tr("cmd-edit-replace")
                } else {
                    tr("common-save")
                };
                writer.text_styled(save_btn.child(1), context.styles.text.accent, &label);
            }
            writer.end();
        },
    );

    writer.end();
    writer.end();
}
