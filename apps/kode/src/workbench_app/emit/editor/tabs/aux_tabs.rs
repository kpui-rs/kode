// @author kongweiguang
#![deny(unsafe_code)]

//! Diff and non-buffer preview tab emitters rendered alongside the registry tab strip.
//!
//! These share the flat `36px` tab shell and the shared `2px` bottom accent indicator with the
//! real registry tabs, but are driven by transient preview/diff projections rather than the
//! live `DocumentRegistry` tab list.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::common::{RenderContext, command_action};
use super::window::truncate_tab_label;
use super::{TAB_ACTIVE_INDICATOR_HEIGHT_PX, TAB_UNDERLINE_CHILD};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::Command;

/// Emits the active Diff tab with its `2px` bottom accent indicator.
pub(super) fn emit_diff_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    diff: &crate::workbench_app::controller::DiffViewData,
    node: NodeKey,
) {
    let file_name = diff.path.rsplit(['/', '\\']).next().unwrap_or(&diff.path);
    let raw_diff_lbl = tr_args(
        "editor-diff-tab-label",
        &[("name", kode_core::i18n::ArgValue::Str(file_name))],
    );
    let label = truncate_tab_label(&raw_diff_lbl, 28);
    writer.begin_container(node, context.styles.shell.editor.tab_active);
    writer.on_secondary_click(
        context
            .routes
            .open_tab_menu
            .bind(super::super::tab_menu::DIFF_TAB_MENU_VIEW_RAW),
    );
    writer.a11y(SemanticRole::TabItem, &label);
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_content,
        |writer| {
            writer.icon_source(
                node.child(3),
                KodeIcon::DiffSideBySide.source(),
                context.styles.text.accent,
            );
            writer.text_styled(node.child(4), context.styles.shell.editor.tab_label, &label);
            let close_lbl = tr_args(
                "editor-tab-close",
                &[("name", kode_core::i18n::ArgValue::Str(&label))],
            );
            super::super::super::common::icon_button_a11y(
                writer,
                node.child(5),
                context.styles.shell.editor.tab_close,
                KodeIcon::Close,
                context.styles.text.inherit_sm,
                super::super::super::common::g3_action(
                    context,
                    crate::workbench_app::messages::G3Command::DiffClose,
                ),
                (SemanticRole::Button, &close_lbl),
            );
        },
    );
    writer.begin_container(
        node.child(TAB_UNDERLINE_CHILD),
        context.styles.shell.editor.tab_accent,
    );
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        0.0,
        TAB_ACTIVE_INDICATOR_HEIGHT_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
    writer.end();
}

/// Emits an active tab for non-buffer previews (image, SVG, CSV, binary) with close button.
pub(super) fn emit_preview_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    raw_name: &str,
    node: NodeKey,
) {
    let label = truncate_tab_label(raw_name, 28);
    writer.begin_container(node, context.styles.shell.editor.tab_active);
    writer.a11y(SemanticRole::TabItem, &label);
    writer.container(
        node.child(2),
        context.styles.shell.editor.tab_content,
        |writer| {
            writer.icon_source(node.child(3), KodeIcon::Preview.source(), context.styles.text.accent);
            writer.text_styled(node.child(4), context.styles.shell.editor.tab_label, &label);
            let close_lbl = tr_args(
                "editor-tab-close",
                &[("name", kode_core::i18n::ArgValue::Str(&label))],
            );
            super::super::super::common::icon_button_a11y(
                writer,
                node.child(5),
                context.styles.shell.editor.tab_close,
                KodeIcon::Close,
                context.styles.text.inherit_sm,
                command_action(context, Command::ClosePreview),
                (SemanticRole::Button, &close_lbl),
            );
        },
    );
    writer.begin_container(
        node.child(TAB_UNDERLINE_CHILD),
        context.styles.shell.editor.tab_accent,
    );
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        0.0,
        TAB_ACTIVE_INDICATOR_HEIGHT_PX,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
    writer.end();
}
