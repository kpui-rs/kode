// @author kongweiguang

//! Topbar Branch Picker Popover (`300..360px`, unlimited virtualized list, fuzzy ranking,
//! live search across actions/branches/recent, smart-checkout prompt, and tracked flow banners).

mod actions_view;
mod flow_banner;
mod inline_forms;
mod list_view;
mod multi_repo;
mod widgets;

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;

#[cfg(test)]
pub(crate) use self::actions_view::branch_action_matches;
#[cfg(test)]
pub(crate) use self::widgets::{
    BranchRowBudget, branch_name_max_chars, format_detached_head, truncate_branch_name,
};
#[cfg(test)]
pub(crate) use super::branch_actions::{
    branch_virtual_slice, branch_visible_rows, clamp_branch_popup_scroll,
};
#[cfg(test)]
pub(crate) use super::branch_actions::{
    create_branch_fallback_label_for_names, pull_action_label, rank_branch_ref_indices,
};
#[cfg(test)]
use crate::workbench_app::i18n::{tr, tr_args};
#[cfg(test)]
use kode_core::i18n::ArgValue;

#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::BRANCH_PICKER_MAX_HEIGHT_PX;
#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::BRANCH_PICKER_RADIUS_PX;
#[cfg(test)]
pub(crate) const BRANCH_PICKER_MIN_WIDTH_PX: f32 = 300.0;
#[cfg(test)]
pub(crate) const BRANCH_PICKER_MAX_WIDTH_PX: f32 = 360.0;
const BRANCH_SCROLLBAR_GUTTER_PX: f32 = 10.0;

/// Scrollbar gutter state shared by section headers and branch rows.
#[derive(Clone, Copy)]
pub(super) enum ScrollbarGutter {
    Hidden,
    Visible,
}

/// Applies a fixed width (and optional fixed height) override to the last emitted node.
pub(super) fn apply_list_bounds(writer: &mut SlotWriter, width_px: f32, height_px: Option<f32>) {
    let flags = if height_px.is_some() {
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H
    } else {
        LayoutOverrideFlags::FIXED_W
    };
    let height = height_px.unwrap_or(0.0);
    if let Ok(over) = LayoutOverride::new_checked(width_px, height, 0.0, 0.0, flags) {
        writer.set_layout_override(over);
    }
}

/// Applies a fixed-height override to the last emitted node for stable virtual row pitch.
pub(super) fn apply_row_height(writer: &mut SlotWriter, height_px: f32) {
    if let Ok(over) =
        LayoutOverride::new_checked(0.0, height_px, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(over);
    }
}

/// Emits the complete interactive Branch popup inside the shared popup menu surface.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>, menu: NodeKey) {
    if context.shell.branch_flow.prompt.is_some() {
        flow_banner::emit_branch_flow_banner(writer, context, menu.child(3));
        return;
    }
    actions_view::emit_filter_input(writer, context, menu.child(1));
    actions_view::emit_quick_actions(writer, context, menu.child(2));
    flow_banner::emit_branch_flow_banner(writer, context, menu.child(3));
    inline_forms::emit_inline_form(writer, context, menu.child(15));
    actions_view::emit_new_branch_section(writer, context, menu.child(20));
    list_view::emit_branch_list(writer, context, menu.child(40));
}

#[cfg(test)]
#[path = "branch/flow_tests.rs"]
mod flow_tests;
#[cfg(test)]
#[path = "branch/popup_tests.rs"]
mod popup_tests;
#[cfg(test)]
#[path = "branch/w22_tests.rs"]
mod w22_tests;
#[cfg(test)]
#[path = "branch_tests.rs"]
mod tests;
