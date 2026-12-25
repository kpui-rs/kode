// @author kongweiguang
#![deny(unsafe_code)]

//! Caret-flip geometry, Signature Help, Peek Definition/References (`260px`), and Rename preview dialog.

use kpui::kit::Anchored;
use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, Point, Px, Size, SlotWriter};

use super::super::super::common::{RenderContext, command_action, key, text_button};
use super::LspPopupStyles;
use crate::workbench_app::lsp_bridge::{PeekPopupState, RenamePreviewState, SignatureHelpState};
use crate::workbench_app::messages::Command;

/// Minimum vertical space required below the caret before flipping completion above.
pub(crate) const COMPLETION_FLIP_THRESHOLD_PX: f32 = 220.0;
/// Safe margin clamping floating LSP popups inside the window edges.
pub(crate) const POPUP_WINDOW_MARGIN_PX: f32 = 8.0;
/// Fixed height of the inline Peek Definition / References card.
pub(crate) const PEEK_CARD_HEIGHT_PX: f32 = 260.0;

/// Solves a caret-anchored popup origin, flipping above the caret if `< 220px` remain below.
#[must_use]
pub(crate) fn compute_caret_popup_origin(
    caret: Point<Px>,
    caret_line_h: f32,
    popup_size: Size<Px>,
    viewport: Size<Px>,
) -> Point<Px> {
    let below_space = (viewport.height.0 - (caret.y.0 + caret_line_h) - POPUP_WINDOW_MARGIN_PX).max(0.0);
    let y = if below_space < COMPLETION_FLIP_THRESHOLD_PX {
        (caret.y.0 - popup_size.height.0 - 2.0).max(POPUP_WINDOW_MARGIN_PX)
    } else {
        (caret.y.0 + caret_line_h + 2.0)
            .min((viewport.height.0 - popup_size.height.0 - POPUP_WINDOW_MARGIN_PX).max(POPUP_WINDOW_MARGIN_PX))
    };
    let x = caret
        .x
        .0
        .clamp(
            POPUP_WINDOW_MARGIN_PX,
            (viewport.width.0 - popup_size.width.0 - POPUP_WINDOW_MARGIN_PX)
                .max(POPUP_WINDOW_MARGIN_PX),
        );
    Point::new(Px(x), Px(y))
}

/// Emits Signature Help anchored **above** the caret so it never covers completion below.
pub(crate) fn emit_signature_help(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &SignatureHelpState,
    caret: Point<Px>,
) {
    if !state.open || state.signatures.is_empty() {
        return;
    }
    let idx = state.active_signature.min(state.signatures.len() - 1);
    let text = &state.signatures[idx];
    let counter = format!("{}/{}", idx + 1, state.signatures.len());
    let origin = Point::new(
        Px(caret.x.0.max(POPUP_WINDOW_MARGIN_PX)),
        Px((caret.y.0 - 34.0).max(POPUP_WINDOW_MARGIN_PX)),
    );
    let node = key("kode/lsp/signature");
    writer.begin_container(node, styles.card);
    Anchored::apply_offset(writer, origin.x.0, origin.y.0);
    writer.text_styled(node.child(1), context.styles.text.dim, &counter);
    writer.text_styled(node.child(2), context.styles.text.body, text);
    writer.end();
}

/// Emits the inline `260.0px` Peek Definition / References card below the active line.
pub(crate) fn emit_peek_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &PeekPopupState,
    dismiss: BoundAction,
) {
    if !state.open {
        return;
    }
    let node = key("kode/lsp/peek");
    writer.begin_container(node, styles.card);
    if let Ok(ov) = LayoutOverride::new_checked(
        0.0,
        PEEK_CARD_HEIGHT_PX,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.text_styled(node.child(1), context.styles.text.title, &state.title);
    let close_label = crate::workbench_app::i18n::tr("common-close");
    text_button(
        writer,
        node.child(2),
        context.styles.shell.controls.button_for(&close_label, false),
        &close_label,
        context.styles.text.body,
        dismiss,
    );
    for (idx, loc) in state.locations.iter().take(12).enumerate() {
        let label = format!("{}:{}:{}", loc.path, loc.line, loc.col);
        writer.text_styled(node.child(10 + idx as u64), context.styles.text.muted, &label);
    }
    writer.end();
}

/// Emits the multi-file Rename `DiffPreviewDialog` when two or more files are affected.
pub(crate) fn emit_rename_preview_dialog(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &LspPopupStyles,
    state: &RenamePreviewState,
    confirm: BoundAction,
    cancel: BoundAction,
) {
    if !state.open {
        return;
    }
    let scrim = key("kode/lsp/rename/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    writer.on_click(cancel);
    let dialog = key("kode/lsp/rename/dialog");
    writer.begin_container(dialog, context.styles.shell.controls.dialog);
    writer.on_click(command_action(context, Command::Noop));
    let heading = crate::workbench_app::i18n::tr_args(
        "editor-lsp-rename-heading",
        &[
            ("symbol", kode_core::i18n::ArgValue::Str(&state.symbol)),
            ("new_name", kode_core::i18n::ArgValue::Str(&state.new_name)),
        ],
    );
    writer.text_styled(dialog.child(1), context.styles.text.title, &heading);
    for (idx, (path, edits)) in state.files.iter().take(16).enumerate() {
        let label = crate::workbench_app::i18n::tr_args(
            "editor-lsp-rename-file-edits",
            &[
                ("path", kode_core::i18n::ArgValue::Str(path)),
                ("edits", kode_core::i18n::ArgValue::Int(*edits as i64)),
            ],
        );
        writer.container(dialog.child(10 + idx as u64), styles.path_box, |writer| {
            writer.text_styled(dialog.child(10 + idx as u64).child(1), context.styles.text.body, &label);
        });
    }
    writer.container(dialog.child(100), context.styles.shell.frame.fit_row, |writer| {
        let apply_label = crate::workbench_app::i18n::tr("editor-lsp-rename-apply");
        text_button(
            writer,
            dialog.child(101),
            context.styles.shell.controls.button_for(&apply_label, true),
            &apply_label,
            context.styles.text.white,
            confirm,
        );
        let cancel_label = crate::workbench_app::i18n::tr("common-cancel");
        text_button(
            writer,
            dialog.child(102),
            context.styles.shell.controls.button_for(&cancel_label, false),
            &cancel_label,
            context.styles.text.body,
            cancel,
        );
    });
    writer.end();
    writer.end();
}
