// @author kongweiguang

//! Topbar Branch Picker Popover (`300..360px`, unlimited virtualized list, fuzzy ranking,
//! live search across actions/branches/recent, smart-checkout prompt, and tracked flow banners).

mod actions_view;
mod flow_banner;
mod inline_forms;
mod list_view;
mod multi_repo;
mod quick_strip;
mod widgets;

use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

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
    // Expose Menu on the popup card so UIA does not collapse child rows into one composite Button.
    writer.a11y(SemanticRole::Menu, "Branch Menu");
    if context.shell.branch_flow.prompt.is_some() {
        flow_banner::emit_branch_flow_banner(writer, context, menu.child(3));
        return;
    }
    actions_view::emit_filter_input(writer, context, menu.child(1));
    quick_strip::emit_quick_action_strip(writer, context, menu.child(4));
    actions_view::emit_quick_actions(writer, context, menu.child(2));
    flow_banner::emit_branch_flow_banner(writer, context, menu.child(3));
    inline_forms::emit_inline_form(writer, context, menu.child(15));
    actions_view::emit_new_branch_section(writer, context, menu.child(20));
    list_view::emit_branch_list(writer, context, menu.child(40));
}

/// Computes a fast `REGION_OVERLAY` invalidation hash covering all visible Branch popup state.
///
/// Returns `0` when the Branch popup is closed so unrelated frames pay zero hashing cost.
pub(crate) fn branch_popup_impact_hash(
    state: &crate::workbench_app::messages::WorkbenchState,
) -> u64 {
    let s = &state.shell;
    if s.open_popup != Some(crate::workbench_app::shell_state::PopupKind::Branch) {
        return 0;
    }
    let mix = |mut h: u64, bytes: &[u8]| {
        for &b in bytes {
            h = h.rotate_left(5) ^ u64::from(b);
        }
        h
    };
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    h = mix(h, s.branch_filter.as_bytes());
    h = mix(h, s.new_branch_name.as_bytes());
    if let Some(err) = s.new_branch_error.as_deref() {
        h = mix(h.rotate_left(3), err.as_bytes());
    }
    if let Some(menu_ref) = s.w6.branch_menu_ref.as_deref() {
        h = mix(h.rotate_left(7), menu_ref.as_bytes());
    }
    h = h.rotate_left(5) ^ u64::from(s.new_branch_checkout);
    h = h.rotate_left(5) ^ u64::from(s.w6.branch_remote_collapsed);
    h = h.rotate_left(5) ^ u64::from(s.w6.branch_alt_held);
    h = h.rotate_left(5) ^ u64::from(s.branch_flow.prompt.is_some());
    h = h.rotate_left(5) ^ u64::from(s.branch_flow.error.is_some());
    h = h.rotate_left(5) ^ u64::from(s.branch_flow.is_busy());
    h = h.rotate_left(5) ^ (s.w6.branch_popup_scroll as u64);
    h = h.rotate_left(5) ^ (s.w6.branch_scroll_offset as u64);
    h = h.rotate_left(5) ^ (s.w6.branch_prefs.favorites.len() as u64);
    h = h.rotate_left(5) ^ s.branch_flow.selected_row.map_or(0, |idx| 1 + idx as u64);
    if let Some(form) = s.branch_flow.inline_form.as_ref() {
        use crate::workbench_app::controller::git_commit::branch_ops::ui::BranchInlineForm;
        match form {
            BranchInlineForm::CheckoutTag { input, error } => {
                h = mix(h ^ 1, input.as_bytes());
                if let Some(e) = error.as_deref() {
                    h = mix(h, e.as_bytes());
                }
            }
            BranchInlineForm::NewWorktree {
                branch,
                path,
                focus_path,
                create_branch,
                error,
                ..
            } => {
                h = mix(h ^ 2, branch.as_bytes());
                h = mix(h, path.as_bytes());
                h ^= (u64::from(*focus_path) << 8) | (u64::from(*create_branch) << 9);
                if let Some(e) = error.as_deref() {
                    h = mix(h, e.as_bytes());
                }
            }
            BranchInlineForm::RenameBranch {
                old_name,
                new_name,
                error,
                ..
            } => {
                h = mix(h ^ 3, old_name.as_bytes());
                h = mix(h, new_name.as_bytes());
                if let Some(e) = error.as_deref() {
                    h = mix(h, e.as_bytes());
                }
            }
        }
    }
    if let Ok(c) = state.controller.try_borrow() {
        h = mix(h.rotate_left(3), c.active_branch_label().as_bytes());
        let list = c.branch_inventory();
        h = h.rotate_left(5) ^ ((list.local().len() as u64) << 16) ^ (list.remote().len() as u64);
    }
    h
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
#[path = "branch/w39_tests.rs"]
mod w39_tests;
#[cfg(test)]
#[path = "branch/w55_tests.rs"]
mod w55_tests;
#[cfg(test)]
#[path = "branch/w56_tests.rs"]
mod w56_tests;
#[cfg(test)]
#[path = "branch_tests.rs"]
mod tests;
