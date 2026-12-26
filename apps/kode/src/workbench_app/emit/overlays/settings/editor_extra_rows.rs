// @author kongweiguang
#![deny(unsafe_code)]

//! Wave P7-6A extra Editor Settings rows for `editor.renderWhitespace` and `editor.cursorStyle`.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::RenderContext;
use super::provenance::{SettingRowMeta, setting_row_with_meta};
use super::widgets::{h3_action, segmented_selector};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;

/// Emits `Render Whitespace` (`None | Selection | All`) and `Cursor Style` (`Line | Block | Underline`).
pub(super) fn emit_editor_visual_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
) {
    let v5 = &context.shell.settings.v5;
    setting_row_with_meta(
        writer,
        context,
        parent.child(25),
        SettingRowMeta {
            title: &tr("settings-whitespace-title"),
            description: &tr("settings-whitespace-desc"),
            jsonc_key: "editor.renderWhitespace",
            locked_by_trust: false,
        },
        |writer| {
            let none_lbl = tr("settings-whitespace-none");
            let sel_lbl = tr("settings-whitespace-selection");
            let all_lbl = tr("settings-whitespace-all");
            let active = v5.render_whitespace.as_str();
            let options = [
                (none_lbl.as_str(), active == "none", h3_action(context, SettingsH3Action::SetRenderWhitespace(0))),
                (sel_lbl.as_str(), active == "selection", h3_action(context, SettingsH3Action::SetRenderWhitespace(1))),
                (all_lbl.as_str(), active == "all", h3_action(context, SettingsH3Action::SetRenderWhitespace(2))),
            ];
            segmented_selector(writer, context, parent.child(26), &options);
        },
    );
    setting_row_with_meta(
        writer,
        context,
        parent.child(27),
        SettingRowMeta {
            title: &tr("settings-cursor-style-title"),
            description: &tr("settings-cursor-style-desc"),
            jsonc_key: "editor.cursorStyle",
            locked_by_trust: false,
        },
        |writer| {
            let line_lbl = tr("settings-cursor-style-line");
            let block_lbl = tr("settings-cursor-style-block");
            let under_lbl = tr("settings-cursor-style-underline");
            let active = v5.cursor_style.as_str();
            let options = [
                (line_lbl.as_str(), active == "line", h3_action(context, SettingsH3Action::SetCursorStyle(0))),
                (block_lbl.as_str(), active == "block", h3_action(context, SettingsH3Action::SetCursorStyle(1))),
                (under_lbl.as_str(), active == "underline", h3_action(context, SettingsH3Action::SetCursorStyle(2))),
            ];
            segmented_selector(writer, context, parent.child(28), &options);
        },
    );
}
