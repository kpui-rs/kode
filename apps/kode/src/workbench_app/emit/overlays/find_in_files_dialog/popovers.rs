// @author kongweiguang
#![deny(unsafe_code)]

//! Compact header dropdown popovers for the `File mask:` preset selector and filter funnel.

use crate::icons::KodeIcon;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::messages::Command;

use super::actions::{FILE_MASK_PRESETS, FindModalAction};
use super::inputs::{apply_fixed_h, apply_fixed_size};
use super::{FindInFilesDialogState, modal_action};

/// Emits floating header popovers anchored cleanly beneath `[*.rs v]` or the filter funnel.
pub(super) fn emit_header_popovers(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    card_w: f32,
) {
    let modal = &state.view_state.modal;
    if modal.file_mask_menu_open {
        let menu_w = 148.0_f32;
        let menu_h = (FILE_MASK_PRESETS.len() as f32 * 26.0) + 12.0;
        let x = (card_w - menu_w - 68.0).max(8.0);
        let y = 34.0_f32;
        let menu_node = node.child(900);
        writer.begin_container(menu_node, context.styles.shell.settings.dropdown.popup_card);
        let _ = kpui::kit::LocalOffset::apply_box(writer, x, y, menu_w, menu_h);
        let current = state.view_state.filters.include_spec.trim();
        for (idx, preset) in FILE_MASK_PRESETS.iter().enumerate() {
            let active = current == *preset;
            let row_style = if active {
                context.styles.shell.settings.dropdown.option_row_active
            } else {
                context.styles.shell.settings.dropdown.option_row
            };
            let item = menu_node.child(10 + idx as u64);
            writer.begin_container(item, row_style);
            apply_fixed_h(writer, 24.0);
            writer.on_click(modal_action(context, FindModalAction::SetFileMaskPreset(idx as u8)));
            writer.a11y(SemanticRole::Button, preset);
            writer.text_styled(
                item.child(1),
                if active { context.styles.text.accent } else { context.styles.text.body },
                preset,
            );
            writer.end();
        }
        writer.end();
    }
    if modal.filter_menu_open {
        let menu_w = 244.0_f32;
        let menu_h = 118.0_f32;
        let x = (card_w - menu_w - 30.0).max(8.0);
        let y = 34.0_f32;
        let menu_node = node.child(920);
        writer.begin_container(menu_node, context.styles.shell.settings.dropdown.popup_card);
        let _ = kpui::kit::LocalOffset::apply_box(writer, x, y, menu_w, menu_h);

        let exclude_spec = state.view_state.filters.exclude_spec.as_str();
        let has_target = kode_core::search::split_glob_patterns(exclude_spec)
            .iter()
            .any(|t| t == "target/**");
        let has_node = kode_core::search::split_glob_patterns(exclude_spec)
            .iter()
            .any(|t| t == "node_modules/**");

        emit_filter_check_row(
            writer,
            context,
            menu_node.child(1),
            state.view_state.scope.include_ignored,
            &crate::workbench_app::i18n::tr("search-filter-include-ignored"),
            command_action(context, Command::SearchToggleIncludeIgnored),
        );
        emit_filter_check_row(
            writer,
            context,
            menu_node.child(2),
            has_target,
            &crate::workbench_app::i18n::tr("search-filter-exclude-target"),
            modal_action(context, FindModalAction::ToggleExcludePreset(0)),
        );
        emit_filter_check_row(
            writer,
            context,
            menu_node.child(3),
            has_node,
            &crate::workbench_app::i18n::tr("search-filter-exclude-node"),
            modal_action(context, FindModalAction::ToggleExcludePreset(1)),
        );
        let clear_node = menu_node.child(4);
        writer.begin_container(clear_node, context.styles.shell.settings.dropdown.option_row);
        apply_fixed_h(writer, 24.0);
        writer.on_click(modal_action(context, FindModalAction::ToggleExcludePreset(2)));
        let clear_label = crate::workbench_app::i18n::tr("search-filter-clear-excludes");
        writer.a11y(SemanticRole::Button, &clear_label);
        writer.text_styled(
            clear_node.child(1),
            if exclude_spec.is_empty() {
                context.styles.text.dim
            } else {
                context.styles.text.muted
            },
            &clear_label,
        );
        writer.end();
        writer.end();
    }
}

/// Emits one checkable row inside the compact header filter popover.
fn emit_filter_check_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    checked: bool,
    label: &str,
    action: kpui::prelude::BoundAction,
) {
    writer.begin_container(row_node, context.styles.shell.settings.dropdown.option_row);
    apply_fixed_h(writer, 24.0);
    writer.on_click(action);
    writer.a11y(SemanticRole::CheckBox, label);
    let box_style = if checked {
        context.styles.search_panel.chip_active
    } else {
        context.styles.search_panel.chip_idle
    };
    let box_node = row_node.child(1);
    writer.begin_container(box_node, box_style);
    apply_fixed_size(writer, 14.0, 14.0);
    if checked {
        writer.icon_source(
            box_node.child(1),
            KodeIcon::Check.source(),
            context.styles.text.white,
        );
    }
    writer.end();
    writer.text_styled(row_node.child(2), context.styles.text.body, label);
    writer.end();
}
