// @author kongweiguang
#![deny(unsafe_code)]

//! Shared modal scrim, centered dialog card, input preview, and footer button emitters for overlays.

use kpui::prelude::{
    BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter, StyleId,
};

use super::mark_scrim_a11y;
use crate::workbench_app::emit::common::{RenderContext, command_action, spacer, text_button};
use crate::workbench_app::messages::Command;

/// Geometry, style, and accessibility specification for a centered modal scrim and dialog card.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ModalShellSpec<'a> {
    pub(crate) scrim_key: NodeKey,
    pub(crate) card_key: NodeKey,
    pub(crate) scrim_style: StyleId,
    pub(crate) card_style: StyleId,
    pub(crate) dismiss_action: BoundAction,
    pub(crate) card_noop_action: Option<BoundAction>,
    pub(crate) dialog_a11y_title: Option<&'a str>,
    pub(crate) fixed_size: Option<(f32, f32)>,
}

impl<'a> ModalShellSpec<'a> {
    /// Builds a standard centered dialog using `controls.scrim` and `controls.dialog`.
    #[must_use]
    pub(crate) fn standard(
        context: &RenderContext<'_>,
        scrim_key: NodeKey,
        card_key: NodeKey,
        dismiss_action: BoundAction,
        dialog_a11y_title: Option<&'a str>,
    ) -> Self {
        Self {
            scrim_key,
            card_key,
            scrim_style: context.styles.shell.controls.scrim,
            card_style: context.styles.shell.controls.dialog,
            dismiss_action,
            card_noop_action: None,
            dialog_a11y_title,
            fixed_size: None,
        }
    }

    /// Overrides the scrim style (for example `controls.popup_scrim`).
    #[must_use]
    pub(crate) const fn with_scrim_style(mut self, style: StyleId) -> Self {
        self.scrim_style = style;
        self
    }

    /// Overrides the card style (for example `controls.wide_dialog` or `dock.commit_footer`).
    #[must_use]
    pub(crate) const fn with_card_style(mut self, style: StyleId) -> Self {
        self.card_style = style;
        self
    }

    /// Replaces the default `Command::Noop` click swallow inside the card body.
    #[must_use]
    pub(crate) const fn with_card_noop(mut self, action: BoundAction) -> Self {
        self.card_noop_action = Some(action);
        self
    }

    /// Applies an optional fixed width and/or height override (`0.0` leaves an axis unconstrained).
    #[must_use]
    pub(crate) const fn with_fixed_size(mut self, width_px: f32, height_px: f32) -> Self {
        self.fixed_size = Some((width_px, height_px));
        self
    }
}

/// Action button descriptor consumed by [`emit_footer_pair`] and [`emit_footer_buttons`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct ModalButtonSpec<'a> {
    pub(crate) key: NodeKey,
    pub(crate) label: &'a str,
    pub(crate) style: StyleId,
    pub(crate) fg: StyleId,
    pub(crate) action: BoundAction,
}

impl<'a> ModalButtonSpec<'a> {
    /// Constructs a modal action button specification with explicit key, style, ink, and action.
    #[must_use]
    pub(crate) const fn new(
        key: NodeKey,
        label: &'a str,
        style: StyleId,
        fg: StyleId,
        action: BoundAction,
    ) -> Self {
        Self {
            key,
            label,
            style,
            fg,
            action,
        }
    }
}

/// Emits a click-outside scrim (`SemanticRole::Region`) and centered modal dialog card.
///
/// Swallows inner clicks with `Command::Noop` (or `spec.card_noop_action`) so non-button clicks
/// inside the dialog never bubble through to dismiss the scrim.
pub(crate) fn emit_modal_shell(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    spec: ModalShellSpec<'_>,
    body: impl FnOnce(&mut SlotWriter),
) {
    writer.begin_container(spec.scrim_key, spec.scrim_style);
    mark_scrim_a11y(writer);
    writer.on_click(spec.dismiss_action);
    writer.begin_container(spec.card_key, spec.card_style);
    if let Some((w, h)) = spec.fixed_size {
        let flags = match (w > 0.0, h > 0.0) {
            (true, true) => Some(LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H),
            (true, false) => Some(LayoutOverrideFlags::FIXED_W),
            (false, true) => Some(LayoutOverrideFlags::FIXED_H),
            (false, false) => None,
        };
        if let Some(flags) = flags
            && let Ok(ov) = LayoutOverride::new_checked(w, h, 0.0, 0.0, flags)
        {
            writer.set_layout_override(ov);
        }
    }
    if let Some(title) = spec.dialog_a11y_title {
        writer.a11y(SemanticRole::Dialog, title);
    }
    let noop = spec
        .card_noop_action
        .unwrap_or_else(|| command_action(context, Command::Noop));
    writer.on_click(noop);
    body(writer);
    writer.end();
    writer.end();
}

/// Emits a modal footer `fit_row` containing an optional leading spacer and action buttons.
pub(crate) fn emit_footer_buttons(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    footer_key: NodeKey,
    spacer_key: Option<NodeKey>,
    buttons: &[ModalButtonSpec<'_>],
) {
    writer.container(footer_key, context.styles.shell.frame.fit_row, |writer| {
        if let Some(sp_key) = spacer_key {
            spacer(writer, context, sp_key);
        }
        for btn in buttons {
            text_button(writer, btn.key, btn.style, btn.label, btn.fg, btn.action);
        }
    });
}

/// Emits a standard single-line text input preview container using `dock.input`.
pub(crate) fn emit_input_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    input_key: NodeKey,
    value: &str,
    placeholder: &str,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(input_key, context.styles.shell.dock.input, |writer| {
        let (shown, style) = if value.is_empty() {
            (placeholder, styles.log_filter_placeholder)
        } else {
            (value, styles.log_filter_text)
        };
        writer.text_styled(input_key.child(1), style, shown);
    });
}
