// @author kongweiguang
#![deny(unsafe_code)]

//! Unified `560px` Floating Picker overlay emitter (`bar 36px`, `row 24/38px`, `top 52px`).

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, Route, SlotWriter};

use super::super::common::{RenderContext, command_action, icon_button, key, spacer};
use crate::workbench_app::messages::Command;
use crate::workbench_app::picker::{
    PICKER_BAR_H_PX, PICKER_MAX_VISIBLE_ROWS, PICKER_TOP_OFFSET_PX, PickerMode, PickerRow,
    PickerState, picker_width_for,
};

/// Optional interactive route hooks for the unified Floating Picker.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FloatingPickerActions {
    pub(crate) dismiss: Option<BoundAction>,
    pub(crate) accept_row: Option<Route<u64>>,
    pub(crate) rebind_gear: Option<Route<u64>>,
}

/// Emits the centered `560px` Floating Picker (`min(560, window_w - 32)`) when `state.open`.
pub(crate) fn emit_floating_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &PickerState,
    actions: FloatingPickerActions,
) {
    if !state.open {
        return;
    }
    let width = picker_width_for(context.viewport.width.0);
    let x = ((context.viewport.width.0 - width) * 0.5
        - crate::workbench_app::chrome::tokens::SCRIM_PAD_PX)
        .max(0.0);
    let scrim = key("kode/floating_picker/scrim");
    let card = key("kode/floating_picker/card");
    let dismiss = actions
        .dismiss
        .unwrap_or_else(|| command_action(context, Command::CloseOverlays));

    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    let _ = kpui::kit::Anchored::apply_box(writer, 0.0, 0.0, context.viewport.width.0.max(1.0), context.viewport.height.0.max(1.0));
    writer.on_click(dismiss);
    writer.begin_container(card, context.styles.shell.controls.dialog);
    let _ = kpui::kit::Anchored::apply_fixed_width(writer, x, PICKER_TOP_OFFSET_PX, width);
    writer.on_click(command_action(context, Command::Noop));

    emit_input_bar(writer, context, card.child(1), state);
    writer.begin_container(card.child(2), context.styles.shell.git_diff.diff_divider_h);
    writer.end();
    emit_rows_list(writer, context, card.child(3), state, &actions);

    writer.end();
    writer.end();
}

fn emit_input_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &PickerState,
) {
    writer.begin_container(node, context.styles.shell.dock.input);
    if let Ok(ov) = LayoutOverride::new_checked(
        0.0,
        PICKER_BAR_H_PX,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.icon_source(node.child(1), KodeIcon::Search.source(), context.styles.text.muted);
    let body = PickerMode::strip_prefix(&state.query);
    if body.is_empty() {
        writer.text_static(
            node.child(2),
            context.styles.text.dim,
            state.mode.placeholder(),
        );
    } else {
        writer.text_styled(node.child(2), context.styles.text.body, body);
    }
    spacer(writer, context, node.child(3));
    let count_text = format!("{}", state.rows.len());
    writer.text_styled(node.child(4), context.styles.text.dim, &count_text);
    writer.end();
}

fn emit_rows_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    list_node: NodeKey,
    state: &PickerState,
    actions: &FloatingPickerActions,
) {
    if state.mode == PickerMode::GoToLine
        && let Some(target) = state.live_line_target()
    {
        let note = {
            let key = if target.clamped {
                "common-picker-preview-line-clamped"
            } else {
                "common-picker-preview-line"
            };
            crate::workbench_app::i18n::tr_args(
                key,
                &[
                    ("line", kode_core::i18n::ArgValue::Int(target.line as i64)),
                    ("col", kode_core::i18n::ArgValue::Int(target.col as i64)),
                ],
            )
        };
        writer.text_styled(list_node.child(1), context.styles.text.accent, &note);
        return;
    }
    if state.rows.is_empty() {
        let empty = crate::workbench_app::i18n::tr("common-picker-empty");
        writer.text_styled(list_node.child(2), context.styles.text.dim, &empty);
        return;
    }
    let row_h = state.mode.row_height_px();
    let end = (state.scroll_offset + PICKER_MAX_VISIBLE_ROWS).min(state.rows.len());
    for (rel, row) in state.rows[state.scroll_offset..end].iter().enumerate() {
        let abs_idx = state.scroll_offset + rel;
        emit_picker_row(
            writer,
            context,
            list_node.child(10 + rel as u64),
            row,
            abs_idx,
            abs_idx == state.selected,
            row_h,
            actions,
        );
    }
}

#[allow(clippy::too_many_arguments, reason = "Row presentation fields from PickerState")]
fn emit_picker_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    row: &PickerRow,
    abs_idx: usize,
    selected: bool,
    row_h: f32,
    actions: &FloatingPickerActions,
) {
    let styles = &context.styles.shell.git_diff;
    writer.begin_container(
        node,
        if selected {
            styles.log_row_selected
        } else {
            styles.log_row
        },
    );
    if let Ok(ov) = LayoutOverride::new_checked(0.0, row_h, 0.0, 0.0, LayoutOverrideFlags::FIXED_H) {
        writer.set_layout_override(ov);
    }
    if let Some(accept) = actions.accept_row {
        writer.on_click(accept.bind(abs_idx as u64));
    }
    let is_dark = context.shell.theme == crate::workbench_app::theme::UiTheme::Dark;
    let secondary_fg = if selected && is_dark {
        context.styles.text.body
    } else if selected {
        context.styles.text.muted
    } else {
        context.styles.text.dim
    };
    writer.text_styled(node.child(1), context.styles.text.body, &row.title);
    if !row.subtitle.is_empty() {
        writer.text_styled(node.child(2), secondary_fg, &row.subtitle);
    }
    spacer(writer, context, node.child(3));
    if let Some(badge) = row.badge.as_deref() {
        let badge_fg = if selected {
            context.styles.text.body
        } else {
            context.styles.text.accent
        };
        writer.text_styled(node.child(4), badge_fg, badge);
    }
    if let Some(keycap) = row.keycap.as_deref() {
        writer.container(node.child(5), styles.log_chip, |w| {
            w.text_styled(node.child(5).child(1), context.styles.text.muted, keycap);
        });
    }
    if row.allows_rebind_gear
        && let Some(gear) = actions.rebind_gear
    {
        icon_button(
            writer,
            node.child(6),
            styles.diff_icon_btn,
            KodeIcon::Settings,
            context.styles.text.muted,
            gear.bind(row.id),
        );
    }
    writer.end();
}
