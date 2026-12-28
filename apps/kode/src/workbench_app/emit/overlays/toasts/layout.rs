// @author kongweiguang
#![deny(unsafe_code)]

//! Toast stack and Notifications drawer geometry shared by emission and hit tests.

use crate::workbench_app::chrome::tokens::{
    NOTIFICATION_DRAWER_WIDTH_PX as DRAWER_WIDTH_PX, STATUS_HEIGHT, STRIPE_W, TOAST_WIDTH_PX,
    TOP_BAR,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::services::notifications::NotificationItem;

/// Stack gap matching `settings.grid_col` (`s6` spacing token).
pub(crate) const TOAST_GAP_PX: f32 = 6.0;
pub(crate) const TOAST_MARGIN_PX: f32 = 12.0;
pub(crate) const TOAST_MIN_WIDTH_PX: f32 = 220.0;
pub(crate) const TOAST_PAD_X_PX: f32 = 24.0;
pub(crate) const TOAST_PAD_Y_PX: f32 = 20.0;
pub(crate) const TOAST_ROW_GAP_PX: f32 = 8.0;
pub(crate) const TOAST_ICON_PX: f32 = 16.0;
pub(crate) const TOAST_CLOSE_PX: f32 = 26.0;
const TOAST_TITLE_H_PX: f32 = 18.0;
const TOAST_BODY_H_PX: f32 = 18.0;
const TOAST_PROGRESS_H_PX: f32 = 16.0;
const TOAST_ACTION_H_PX: f32 = 27.0;
const TOAST_OVERFLOW_H_PX: f32 = 18.0;

/// Drawer shell constants mirrored by `notification_drawer_layout` for deterministic hit tests.
const DRAWER_MARGIN_RIGHT_PX: f32 = STRIPE_W + 2.0;
const DRAWER_TOP_PX: f32 = TOP_BAR + 2.0;
const DRAWER_PAD_PX: f32 = 6.0;
const DRAWER_HEADER_H_PX: f32 = 38.0;
const DRAWER_TOOLBAR_H_PX: f32 = 27.0;
const DRAWER_GAP_PX: f32 = 2.0;
const DRAWER_DIVIDER_H_PX: f32 = 1.0;
pub(crate) const DRAWER_ROW_H_PX: f32 = 64.0;
const DRAWER_CHROME_H_PX: f32 = DRAWER_PAD_PX
    + DRAWER_HEADER_H_PX
    + DRAWER_GAP_PX
    + DRAWER_TOOLBAR_H_PX
    + DRAWER_GAP_PX
    + DRAWER_DIVIDER_H_PX
    + DRAWER_GAP_PX;

/// Computed floating Toast stack rectangle used by emission and hit tests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ToastStackLayout {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// Computed Notifications drawer rectangle and anchored section offsets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NotificationDrawerLayout {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) header_y: f32,
    pub(crate) toolbar_y: f32,
    pub(crate) list_y: f32,
    pub(crate) list_height: f32,
}

/// Estimates one Toast card height from the same padding/line metrics used for layout.
fn toast_card_height(item: &NotificationItem) -> f32 {
    let mut height = TOAST_PAD_Y_PX + TOAST_TITLE_H_PX;
    if !item.body.is_empty() {
        height += 2.0 + TOAST_BODY_H_PX;
    }
    if item.progress.is_some() {
        height += 2.0 + TOAST_PROGRESS_H_PX;
    }
    if !item.actions.is_empty() {
        height += 4.0 + TOAST_ACTION_H_PX;
    }
    height
}

/// Placement policy selected by the current modal and bottom-drawer layout state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ToastAnchor {
    BottomRight,
    TopRight,
    AboveDrawer(f32),
}

/// Computes the floating stack rectangle for the given placement constraints.
///
/// Modals anchor toasts at the top-right below the topbar so modal footers stay reachable.
/// An open bottom drawer anchors the stack above it so terminal toolbars and Git diff panes
/// remain unobstructed; otherwise the stack stays bottom-right above the statusbar.
pub(crate) fn toast_stack_layout(
    viewport_w: f32,
    viewport_h: f32,
    items: &[&NotificationItem],
    has_overflow: bool,
    anchor: ToastAnchor,
) -> ToastStackLayout {
    let mut height = 0.0_f32;
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            height += TOAST_GAP_PX;
        }
        height += toast_card_height(item);
    }
    if has_overflow {
        if !items.is_empty() {
            height += TOAST_GAP_PX;
        }
        height += TOAST_OVERFLOW_H_PX;
    }
    let available_w = (viewport_w - 2.0 * TOAST_MARGIN_PX).max(120.0);
    let width = available_w.clamp(TOAST_MIN_WIDTH_PX.min(available_w), TOAST_WIDTH_PX);
    let x = (viewport_w - width - TOAST_MARGIN_PX).max(TOAST_MARGIN_PX);
    let top = TOP_BAR + 8.0;
    let y = match anchor {
        ToastAnchor::TopRight => top,
        ToastAnchor::BottomRight => {
            let bottom_edge = (viewport_h - STATUS_HEIGHT - 10.0).max(top + height);
            (bottom_edge - height).max(top)
        }
        ToastAnchor::AboveDrawer(drawer_h) => {
            let bottom_edge = (viewport_h - STATUS_HEIGHT - drawer_h - 8.0).max(top + height);
            (bottom_edge - height).max(top)
        }
    };
    ToastStackLayout {
        x,
        y,
        width,
        height,
    }
}

/// Computes the top-right Notifications drawer geometry with a top-anchored toolbar and list.
pub(crate) fn notification_drawer_layout(
    viewport_w: f32,
    viewport_h: f32,
) -> NotificationDrawerLayout {
    let available_w = (viewport_w - DRAWER_MARGIN_RIGHT_PX - 12.0).max(180.0);
    let width = DRAWER_WIDTH_PX.min(available_w);
    let x = (viewport_w - DRAWER_MARGIN_RIGHT_PX - width).max(12.0);
    let y = DRAWER_TOP_PX;
    let height = (viewport_h - y - STATUS_HEIGHT - 8.0).max(180.0);
    let header_y = y + DRAWER_PAD_PX;
    let toolbar_y = header_y + DRAWER_HEADER_H_PX + DRAWER_GAP_PX;
    let list_y = y + DRAWER_CHROME_H_PX;
    let list_height = (height - DRAWER_CHROME_H_PX - DRAWER_PAD_PX).max(0.0);
    NotificationDrawerLayout {
        x,
        y,
        width,
        height,
        header_y,
        toolbar_y,
        list_y,
        list_height,
    }
}

/// Computes the maximum history rows that fit inside `list_height`.
pub(crate) fn max_history_rows(list_height: f32) -> usize {
    ((list_height / DRAWER_ROW_H_PX).floor() as usize).max(1)
}

/// Reports whether an open centered modal occupies the bottom footer area.
pub(super) fn modal_blocks_footer(context: &RenderContext<'_>) -> bool {
    let shell = context.shell;
    shell.settings_open
        || shell.new_entry_prompt.is_some()
        || shell.plugin_gui.consent_dialog_open
        || shell.w6.quick_open.open
        || shell.w6.find_in_files_open
        || shell.w6.rebase_dialog.is_some()
        || shell.w6.explorer_rename_prompt.is_some()
        || shell.w6.explorer_trash_confirm.is_some()
        || shell.push_preview_open
        || context
            .w10
            .is_some_and(|w10| w10.shortcuts_modal.is_open() || w10.stripe_menu.is_open())
}
