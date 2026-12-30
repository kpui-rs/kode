// @author kongweiguang
#![deny(unsafe_code)]

//! Unified `460px` modal/form dialog with Tab focus trap and Esc return.

use kpui::prelude::{BoundAction, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, command_action, key, text_button};
use crate::workbench_app::input::splitters::{layout_override_fixed_h, layout_override_fixed_w};
use crate::workbench_app::messages::Command;

pub(crate) use crate::workbench_app::chrome::tokens::{
    MODAL_DIALOG_BTN_H_PX as MODAL_BTN_H_PX, MODAL_DIALOG_BTN_W_PX as MODAL_BTN_W_PX,
    MODAL_DIALOG_FIELD_H_PX as MODAL_FIELD_H_PX, MODAL_DIALOG_LABEL_W_PX as MODAL_LABEL_W_PX,
    MODAL_DIALOG_RADIUS_PX as MODAL_RADIUS_PX, MODAL_DIALOG_TITLE_H_PX as MODAL_TITLE_H_PX,
    MODAL_DIALOG_WIDTH_PX as MODAL_WIDTH_PX,
};

/// One labeled form row inside [`ModalDialogState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModalField {
    pub(crate) label: String,
    pub(crate) value: String,
    pub(crate) placeholder: String,
}

/// Focus-trapped state machine for a unified `460px` confirmation or form modal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModalDialogState {
    pub(crate) open: bool,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) fields: Vec<ModalField>,
    pub(crate) confirm_label: String,
    pub(crate) cancel_label: String,
    pub(crate) danger_confirm: bool,
    pub(crate) focused_slot: usize,
    pub(crate) return_focus_id: Option<u64>,
}

#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Focus-trap API driven by host keyboard routing.")
)]
impl ModalDialogState {
    /// Opens the modal, captures trigger focus ID, and locks focus onto slot `0`.
    pub(crate) fn open_with_focus(&mut self, return_focus_id: Option<u64>) {
        self.open = true;
        self.focused_slot = 0;
        self.return_focus_id = return_focus_id;
    }

    /// Total focusable controls (`fields + Cancel + Confirm`).
    #[must_use]
    pub(crate) fn focus_slot_count(&self) -> usize {
        self.fields.len() + 2
    }

    /// Advances `Tab` focus strictly inside the modal trap.
    pub(crate) fn focus_next(&mut self) -> usize {
        let count = self.focus_slot_count();
        self.focused_slot = (self.focused_slot + 1) % count;
        self.focused_slot
    }

    /// Retreats `Shift+Tab` focus strictly inside the modal trap.
    pub(crate) fn focus_prev(&mut self) -> usize {
        let count = self.focus_slot_count();
        self.focused_slot = if self.focused_slot == 0 {
            count - 1
        } else {
            self.focused_slot - 1
        };
        self.focused_slot
    }

    /// Closes the modal on `Esc` and returns the saved trigger control focus ID.
    pub(crate) fn close_and_restore_focus(&mut self) -> Option<u64> {
        self.open = false;
        self.focused_slot = 0;
        self.return_focus_id.take()
    }
}

/// Emits the unified `460px` modal dialog (`clamp <= window.w - 32px`) with form rows and buttons.
pub(crate) fn emit_modal_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &ModalDialogState,
    on_confirm: BoundAction,
    on_cancel: BoundAction,
) {
    if !state.open {
        return;
    }
    let width = MODAL_WIDTH_PX.min((context.viewport.width.0 - 32.0).max(240.0));
    let _ = (MODAL_RADIUS_PX, MODAL_BTN_W_PX, MODAL_BTN_H_PX);
    let root = key("kode/overlay/modal-dialog");
    writer.begin_container(root, context.styles.shell.controls.popup_scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(on_cancel);
    let card = root.child(1);
    writer.begin_container(card, context.styles.shell.dock.commit_footer);
    // B0: absorb clicks on non-button space inside the card so they never fall through to the
    // scrim's cancel handler (which would dismiss the modal from an accidental inner click).
    writer.on_click(command_action(context, Command::Noop));
    if let Some(ov) = layout_override_fixed_w(width) {
        writer.set_layout_override(ov);
    }
    let header = card.child(1);
    writer.begin_container(header, context.styles.shell.frame.fit_row);
    if let Some(ov) = layout_override_fixed_h(MODAL_TITLE_H_PX) {
        writer.set_layout_override(ov);
    }
    writer.text_styled(header.child(1), context.styles.text.title, &state.title);
    writer.end();
    if !state.description.is_empty() {
        writer.text_styled(card.child(2), context.styles.text.muted, &state.description);
    }
    for (idx, field) in state.fields.iter().enumerate() {
        let row = card.child(10 + idx as u64);
        writer.begin_container(row, context.styles.shell.frame.fit_row);
        if let Some(ov) = layout_override_fixed_h(MODAL_FIELD_H_PX) {
            writer.set_layout_override(ov);
        }
        let label = row.child(1);
        writer.begin_container(label, context.styles.shell.frame.fit_row);
        if let Some(ov) = layout_override_fixed_w(MODAL_LABEL_W_PX) {
            writer.set_layout_override(ov);
        }
        writer.text_styled(label.child(1), context.styles.text.muted, &field.label);
        writer.end();
        let shown = if field.value.is_empty() {
            field.placeholder.as_str()
        } else {
            field.value.as_str()
        };
        writer.text_styled(row.child(2), context.styles.text.body, shown);
        writer.end();
    }
    emit_modal_footer(writer, context, card.child(90), state, on_confirm, on_cancel);
    writer.end();
    writer.end();
}

/// Emits the Cancel / Confirm button row at the bottom of the unified modal dialog.
fn emit_modal_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    footer: kpui::prelude::NodeKey,
    state: &ModalDialogState,
    on_confirm: BoundAction,
    on_cancel: BoundAction,
) {
    writer.container(footer, context.styles.shell.frame.fit_row, |writer| {
        let cancel_owned;
        let cancel = if state.cancel_label.is_empty() {
            cancel_owned = crate::workbench_app::i18n::tr("common-cancel");
            cancel_owned.as_str()
        } else {
            state.cancel_label.as_str()
        };
        let confirm_owned;
        let confirm = if state.confirm_label.is_empty() {
            confirm_owned = crate::workbench_app::i18n::tr("common-confirm");
            confirm_owned.as_str()
        } else {
            state.confirm_label.as_str()
        };
        text_button(
            writer,
            footer.child(1),
            context.styles.shell.settings.footer_secondary,
            cancel,
            context.styles.text.body,
            on_cancel,
        );
        text_button(
            writer,
            footer.child(2),
            context.styles.shell.settings.footer_primary,
            confirm,
            context.styles.text.white,
            on_confirm,
        );
    });
}
