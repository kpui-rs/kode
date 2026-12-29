// @author kongweiguang
#![deny(unsafe_code)]

//! Editable editor font-size field with transient empty state and range feedback on blur.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::common::{RenderContext, command_action, text_button};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;

/// Emits the `- [value] +` control; clicking the value gives the numeric field keyboard focus.
///
/// While focused, the field borrows the shared Settings text-input buffer so Backspace can leave
/// it temporarily empty. Empty or out-of-range input is only reported after blur.
pub(super) fn emit_font_size_field(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let settings = &context.shell.settings;
    let view = settings.settings_view();
    let editing = settings.font_size_editing && !actions::is_custom_font_editing(settings);
    let value = if editing {
        settings.search_query.clone()
    } else {
        format!("{} px", view.font_size)
    };
    writer.container(node, context.styles.shell.settings.grid_col, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.grid_row,
            |writer| {
                text_button(
                    writer,
                    node.child(1).child(1),
                    context.styles.shell.settings.segment_btn,
                    "-",
                    context.styles.text.body,
                    command_action(context, Command::SettingsFontSizeDec),
                );
                let field = node.child(1).child(2);
                let field_style = if editing {
                    context.styles.shell.settings.search_box_active
                } else {
                    context.styles.shell.settings.search_box
                };
                writer.begin_container(field, field_style);
                writer.on_click(super::route(context, actions::FOCUS_FONT_SIZE));
                writer.a11y(SemanticRole::TextBox, &tr("common-settings-fontsize-title"));
                writer.text_styled(field.child(1), context.styles.text.body, &value);
                writer.end();
                text_button(
                    writer,
                    node.child(1).child(3),
                    context.styles.shell.settings.segment_btn,
                    "+",
                    context.styles.text.body,
                    command_action(context, Command::SettingsFontSizeInc),
                );
            },
        );
        if settings.font_size_show_range {
            let range = format!(
                "{}\u{2013}{} px",
                kode_core::workbench::FONT_SIZE_MIN_PX,
                kode_core::workbench::FONT_SIZE_MAX_PX
            );
            writer.text_styled(node.child(2), context.styles.text.warn, &range);
        }
    });
}
