// @author kongweiguang
#![allow(
    dead_code,
    reason = "Retains TabContextMenuAction::raw and closed helpers for tests and future emitters"
)]
#![deny(unsafe_code)]

//! Tab right-click context menu state, exact item definitions, and viewport-clamped emitter.

use kode_core::services::ViewId;
use kpui::prelude::{
    BoundAction, IconId, LayoutOverride, LayoutOverrideFlags, NodeKey, Point, Px, Rect, Size,
    SlotWriter,
};

use super::super::common::{RenderContext, command_action, key, spacer};
use super::super::overlays::context_menu::solve_anchor_point;
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::messages::Command;

/// Logical width reserved when clamping the tab context menu inside the viewport.
pub(crate) const TAB_MENU_WIDTH_PX: f32 = 212.0;

/// Logical height reserved when clamping all eight tab context menu items inside the viewport.
pub(crate) const TAB_MENU_HEIGHT_PX: f32 = 276.0;

/// Stable semantic node keys for click-outside dismissal and the floating context menu card.
pub(crate) const TAB_MENU_SCRIM_KEY: NodeKey = NodeKey::from_str("kode/editor/tab-menu/scrim");
pub(crate) const TAB_MENU_CARD_KEY: NodeKey = NodeKey::from_str("kode/editor/tab-menu/card");

/// All supported actions inside the editor tab right-click context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum TabContextMenuAction {
    Close = 0,
    CloseOthers = 1,
    CloseToRight = 2,
    CloseSaved = 3,
    CloseAll = 4,
    CopyPath = 5,
    RevealInExplorer = 6,
    OpenInSecondarySplit = 7,
}

impl TabContextMenuAction {
    /// Menu items in exact product-spec display order.
    pub(crate) const ALL: [Self; 8] = [
        Self::Close,
        Self::CloseOthers,
        Self::CloseToRight,
        Self::CloseSaved,
        Self::CloseAll,
        Self::CopyPath,
        Self::RevealInExplorer,
        Self::OpenInSecondarySplit,
    ];

    /// Encodes one action into a lossless route payload.
    pub(crate) const fn raw(self) -> u64 {
        self as u64
    }

    /// Decodes a route payload back into a typed tab context menu action.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Close),
            1 => Some(Self::CloseOthers),
            2 => Some(Self::CloseToRight),
            3 => Some(Self::CloseSaved),
            4 => Some(Self::CloseAll),
            5 => Some(Self::CopyPath),
            6 => Some(Self::RevealInExplorer),
            7 => Some(Self::OpenInSecondarySplit),
            _ => None,
        }
    }

    /// Returns the verbatim Chinese label specified for this menu entry.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Close => "关闭",
            Self::CloseOthers => "关闭其他",
            Self::CloseToRight => "关闭右侧",
            Self::CloseSaved => "关闭已保存",
            Self::CloseAll => "全部关闭",
            Self::CopyPath => "复制路径",
            Self::RevealInExplorer => "在资源管理器中显示",
            Self::OpenInSecondarySplit => "在右侧分屏打开",
        }
    }

    /// Returns the built-in vector icon accompanying this entry.
    pub(crate) const fn icon(self) -> IconId {
        match self {
            Self::Close | Self::CloseOthers => IconId::Close,
            Self::CloseToRight => IconId::ArrowRight,
            Self::CloseSaved => IconId::File,
            Self::CloseAll => IconId::Trash,
            Self::CopyPath => IconId::File,
            Self::RevealInExplorer => IconId::FolderOpen,
            Self::OpenInSecondarySplit => IconId::DiffSideBySide,
        }
    }

    /// Returns whether this entry requires a filesystem path (disabled on Welcome/Untitled tabs).
    pub(crate) fn is_enabled(self, state: &TabContextMenuState) -> bool {
        match self {
            Self::CopyPath | Self::RevealInExplorer => !state.target_path.trim().is_empty(),
            _ => state.target_view.is_some(),
        }
    }

    /// Returns whether a subtle grouping separator precedes this entry.
    pub(crate) const fn has_separator_before(self) -> bool {
        matches!(self, Self::CopyPath | Self::OpenInSecondarySplit)
    }
}

/// Live presentation state for the tab right-click context menu overlay.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TabContextMenuState {
    pub(crate) open: bool,
    pub(crate) target_view: Option<ViewId>,
    pub(crate) target_group: EditorGroupId,
    pub(crate) target_path: String,
    pub(crate) anchor_pos: Option<(f32, f32)>,
}

impl TabContextMenuState {
    /// Creates a closed context menu state.
    pub(crate) const fn closed() -> Self {
        Self {
            open: false,
            target_view: None,
            target_group: EditorGroupId::Primary,
            target_path: String::new(),
            anchor_pos: None,
        }
    }

    /// Opens the menu bound to a specific tab view, pane, display path, and pointer coordinate.
    pub(crate) fn open_at(
        &mut self,
        view_id: ViewId,
        group: EditorGroupId,
        target_path: impl Into<String>,
        anchor_pos: Option<(f32, f32)>,
    ) {
        self.open = true;
        self.target_view = Some(view_id);
        self.target_group = group;
        self.target_path = target_path.into();
        self.anchor_pos = anchor_pos;
    }

    /// Closes the menu and clears all captured target metadata.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.target_view = None;
        self.target_path.clear();
        self.anchor_pos = None;
    }

    /// Returns whether the overlay has an active tab target and should render.
    pub(crate) const fn is_open(&self) -> bool {
        self.open && self.target_view.is_some()
    }
}

/// Optional route bindings wired by the Integration Owner for each menu entry.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TabContextMenuBindings {
    pub(crate) dismiss: Option<BoundAction>,
    pub(crate) close: Option<BoundAction>,
    pub(crate) close_others: Option<BoundAction>,
    pub(crate) close_to_right: Option<BoundAction>,
    pub(crate) close_saved: Option<BoundAction>,
    pub(crate) close_all: Option<BoundAction>,
    pub(crate) copy_path: Option<BoundAction>,
    pub(crate) reveal_in_explorer: Option<BoundAction>,
    pub(crate) open_in_secondary_split: Option<BoundAction>,
}

impl TabContextMenuBindings {
    /// Looks up the bound action for one typed menu item.
    pub(crate) const fn action_for(self, action: TabContextMenuAction) -> Option<BoundAction> {
        match action {
            TabContextMenuAction::Close => self.close,
            TabContextMenuAction::CloseOthers => self.close_others,
            TabContextMenuAction::CloseToRight => self.close_to_right,
            TabContextMenuAction::CloseSaved => self.close_saved,
            TabContextMenuAction::CloseAll => self.close_all,
            TabContextMenuAction::CopyPath => self.copy_path,
            TabContextMenuAction::RevealInExplorer => self.reveal_in_explorer,
            TabContextMenuAction::OpenInSecondarySplit => self.open_in_secondary_split,
        }
    }
}

/// Computes a DPI-aware, viewport-clamped logical origin for the tab context menu card.
pub(crate) fn clamp_menu_origin(
    anchor_pos: Option<(f32, f32)>,
    viewport: Size<Px>,
    scale_factor: f64,
) -> Point<Px> {
    let (raw_x, raw_y) = match anchor_pos {
        Some((x, y)) if x.is_finite() && y.is_finite() => (x, y),
        _ => (0.0, 34.0),
    };
    let anchor = Rect {
        origin: Point::new(Px(raw_x), Px(raw_y)),
        size: Size::new(Px(0.0), Px(0.0)),
    };
    let size = Size::new(Px(TAB_MENU_WIDTH_PX), Px(TAB_MENU_HEIGHT_PX));
    solve_anchor_point(anchor, size, viewport, scale_factor)
}

/// Converts the clamped menu origin into a validated KPUI `LayoutOverride` offset.
pub(crate) fn menu_layout_override(
    anchor_pos: Option<(f32, f32)>,
    viewport: Size<Px>,
    scale_factor: f64,
) -> Option<LayoutOverride> {
    let origin = clamp_menu_origin(anchor_pos, viewport, scale_factor);
    LayoutOverride::new_checked(
        0.0,
        0.0,
        origin.x.0,
        origin.y.0,
        LayoutOverrideFlags::OVERLAY_OFFSET,
    )
    .ok()
}

/// Emits the tab right-click context menu overlay positioned cleanly inside viewport bounds.
pub(crate) fn emit_tab_context_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &TabContextMenuState,
    bindings: TabContextMenuBindings,
) {
    if !state.is_open() {
        return;
    }
    let dismiss = bindings
        .dismiss
        .unwrap_or_else(|| command_action(context, Command::CloseOverlays));
    writer.begin_container(
        TAB_MENU_SCRIM_KEY,
        context.styles.shell.controls.popup_scrim,
    );
    writer.on_click(dismiss);
    writer.begin_container(TAB_MENU_CARD_KEY, context.styles.shell.controls.menu);
    if let Some(offset) = menu_layout_override(
        state.anchor_pos,
        context.viewport,
        context.shell.scale_factor,
    ) {
        writer.set_layout_override(offset);
    }
    writer.on_click(command_action(context, Command::Noop));
    for (idx, action) in TabContextMenuAction::ALL.iter().copied().enumerate() {
        if action.has_separator_before() {
            let sep_key = key("kode/editor/tab-menu/sep").child(idx as u64);
            writer.begin_container(sep_key, context.styles.shell.editor.tab_accent_idle);
            writer.end();
        }
        emit_menu_row(writer, context, state, bindings, idx as u64, action);
    }
    writer.end();
    writer.end();
}

/// Emits a single row inside the tab context menu, dimming entries unavailable for the target.
fn emit_menu_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &TabContextMenuState,
    bindings: TabContextMenuBindings,
    slot_index: u64,
    action: TabContextMenuAction,
) {
    let row = TAB_MENU_CARD_KEY.child(10 + slot_index);
    let enabled = action.is_enabled(state);
    let fg = if enabled {
        context.styles.text.body
    } else {
        context.styles.text.dim
    };
    let icon_fg = if enabled {
        context.styles.text.muted
    } else {
        context.styles.text.dim
    };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    if enabled && let Some(bound) = bindings.action_for(action) {
        writer.on_click(bound);
    } else {
        writer.on_click(command_action(context, Command::Noop));
    }
    writer.icon(row.child(1), action.icon(), icon_fg);
    writer.text_styled(row.child(2), fg, action.label());
    spacer(writer, context, row.child(3));
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_labels_match_spec_verbatim_and_round_trip() {
        let labels: Vec<&str> = TabContextMenuAction::ALL
            .iter()
            .map(|action| action.label())
            .collect();
        assert_eq!(
            labels,
            vec![
                "关闭",
                "关闭其他",
                "关闭右侧",
                "关闭已保存",
                "全部关闭",
                "复制路径",
                "在资源管理器中显示",
                "在右侧分屏打开",
            ]
        );
        for action in TabContextMenuAction::ALL {
            assert_eq!(TabContextMenuAction::from_raw(action.raw()), Some(action));
        }
        assert_eq!(TabContextMenuAction::from_raw(99), None);
    }

    #[test]
    fn state_open_close_and_path_enablement() {
        let mut state = TabContextMenuState::closed();
        assert!(!state.is_open());
        assert!(!TabContextMenuAction::Close.is_enabled(&state));

        state.open_at(
            ViewId::new(7),
            EditorGroupId::Secondary,
            "src/main.rs",
            Some((120.0, 48.0)),
        );
        assert!(state.is_open());
        assert_eq!(state.target_view, Some(ViewId::new(7)));
        assert_eq!(state.target_group, EditorGroupId::Secondary);
        assert!(TabContextMenuAction::CopyPath.is_enabled(&state));
        assert!(TabContextMenuAction::RevealInExplorer.is_enabled(&state));

        // Untitled/Welcome tabs without a path disable filesystem actions.
        state.open_at(ViewId::new(8), EditorGroupId::Primary, "", None);
        assert!(!TabContextMenuAction::CopyPath.is_enabled(&state));
        assert!(!TabContextMenuAction::RevealInExplorer.is_enabled(&state));
        assert!(TabContextMenuAction::OpenInSecondarySplit.is_enabled(&state));

        state.close();
        assert!(!state.is_open());
        assert_eq!(state.target_view, None);
        assert!(state.target_path.is_empty());
        assert_eq!(state.anchor_pos, None);
    }

    #[test]
    fn clamp_menu_origin_keeps_card_inside_viewport_and_handles_invalid_coords() {
        let vp = Size::new(Px(1280.0), Px(720.0));
        let edge = clamp_menu_origin(Some((1250.0, 700.0)), vp, 1.0);
        assert!(edge.x.0 >= 0.0);
        assert!(edge.y.0 >= 0.0);
        assert!(edge.x.0 + TAB_MENU_WIDTH_PX <= vp.width.0 + 0.5);
        assert!(edge.y.0 + TAB_MENU_HEIGHT_PX <= vp.height.0 + 0.5);

        let fallback = clamp_menu_origin(Some((f32::NAN, f32::INFINITY)), vp, 1.25);
        assert!(fallback.x.0.is_finite());
        assert!(fallback.y.0.is_finite());
        assert!(fallback.x.0 >= 0.0 && fallback.y.0 >= 0.0);

        let override_opt = menu_layout_override(Some((1250.0, 700.0)), vp, 1.0);
        assert!(override_opt.is_some());
        if let Some(ov) = override_opt {
            assert!(ov.is_overlay());
        }
    }
}
