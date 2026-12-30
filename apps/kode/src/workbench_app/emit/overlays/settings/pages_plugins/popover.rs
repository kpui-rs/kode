// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored compact gear menu popover for Settings -> Plugins (`Install`, `Open Folder`, `Reload`).

use kpui::kit::Anchored;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::{RenderContext, key};
use super::super::{route, scroll};
use super::state;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;

const POPOVER_W_PX: f32 = 210.0;
const POPOVER_RIGHT_OFFSET_PX: f32 = 66.0;

/// Emits the gear popover as a sibling of the Settings scrim so it is never clipped.
pub(crate) fn emit_gear_popover(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !state::view_state().gear_menu_open {
        return;
    }
    let vp_w = context.viewport.width.0.max(1.0);
    let vp_h = context.viewport.height.0.max(1.0);
    let dialog_w = (vp_w - scroll::SCRIM_PAD * 2.0).clamp(0.0, scroll::DIALOG_MAX_W);
    let dialog_h = (vp_h - scroll::SCRIM_PAD * 2.0).clamp(0.0, scroll::DIALOG_MAX_H);
    let dialog_x = (vp_w - dialog_w) * 0.5;
    let dialog_y = (vp_h - dialog_h) * 0.5;
    let pop_x = (dialog_x + dialog_w - POPOVER_RIGHT_OFFSET_PX - POPOVER_W_PX)
        .clamp(8.0, (vp_w - POPOVER_W_PX - 8.0).max(8.0));
    let pop_y = (dialog_y + scroll::TITLEBAR_H + scroll::BREADCRUMB_H).min((vp_h - 120.0).max(8.0));

    let root = key("kode/settings/plugins/gear_scrim");
    writer.begin_container(root, context.styles.shell.settings.dropdown.popup_scrim);
    super::super::super::mark_scrim_a11y(writer);
    let _ = Anchored::apply_box(writer, 0.0, 0.0, vp_w, vp_h);
    writer.on_click(route(context, plugin_actions::PLUGIN_CLOSE_GEAR_MENU));

    let card = key("kode/settings/plugins/gear_menu");
    let ps = &context.styles.shell.settings.plugins;
    writer.begin_container(card, ps.popover_card);
    let _ = Anchored::apply_box(writer, pop_x, pop_y, POPOVER_W_PX, 1.0);
    emit_item(
        writer,
        context,
        card.child(1),
        &tr("settings-plugins-install-disk"),
        plugin_actions::PLUGIN_INSTALL_FROM_DISK,
    );
    emit_item(
        writer,
        context,
        card.child(2),
        &tr("settings-plugins-open-folder"),
        plugin_actions::PLUGIN_OPEN_FOLDER,
    );
    writer.container(
        card.child(3),
        context.styles.shell.controls.menu_separator,
        |_| {},
    );
    emit_item(
        writer,
        context,
        card.child(4),
        &tr("settings-plugins-reload"),
        plugin_actions::PLUGIN_RELOAD,
    );
    writer.end();
    writer.end();
}

fn emit_item(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    action: u64,
) {
    let ps = &context.styles.shell.settings.plugins;
    writer.begin_container(node, ps.popover_item);
    writer.on_click(route(context, action));
    writer.a11y(SemanticRole::MenuItem, label);
    writer.text_styled(node.child(1), context.styles.text.inherit, label);
    writer.end();
}
