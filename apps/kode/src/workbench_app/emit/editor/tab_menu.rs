// @author kongweiguang
#![allow(
    dead_code,
    reason = "Retains TabContextMenuAction::raw and helpers for unit tests and tab context menu wiring."
)]
#![deny(unsafe_code)]

//! Tab right-click context menu with IDEA Windows shortcuts (`Ctrl+F4`, `Shift+F6`).

use kode_core::services::ViewId;
use kpui::kit::{Anchored, ContextMenuPopup, DropdownAnchor, MenuEntry};
use kpui::prelude::{BoundAction, NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};
use kpui::render::IconSource;

use crate::icons::KodeIcon;

use super::super::common::{RenderContext, command_action, key, spacer};
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::messages::Command;

/// Logical dimensions reserved when clamping the tab context menu inside the viewport.
pub(crate) use crate::workbench_app::chrome::tokens::{TAB_MENU_HEIGHT_PX, TAB_MENU_WIDTH_PX};

/// Stable semantic node keys for click-outside dismissal and the floating context menu card.
pub(crate) const TAB_MENU_SCRIM_KEY: NodeKey = NodeKey::from_str("kode/editor/tab-menu/scrim");
pub(crate) const TAB_MENU_CARD_KEY: NodeKey = NodeKey::from_str("kode/editor/tab-menu/card");
/// Sentinel `ViewId` raw value routed through `open_tab_menu` when right-clicking a Diff tab.
pub(crate) const DIFF_TAB_MENU_VIEW_RAW: u64 = u64::MAX - 1;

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
    CloseToLeft = 8,
    TogglePin = 9,
    Rename = 10,
    SplitDown = 11,
    MoveToNewWindow = 12,
    CopyRelativePath = 13,
}

impl TabContextMenuAction {
    /// Menu items in exact WP-C3 product-spec display order.
    pub(crate) const ALL: [Self; 14] = [
        Self::Close,
        Self::CloseOthers,
        Self::CloseToRight,
        Self::CloseToLeft,
        Self::CloseSaved,
        Self::CloseAll,
        Self::TogglePin,
        Self::Rename,
        Self::OpenInSecondarySplit,
        Self::SplitDown,
        Self::MoveToNewWindow,
        Self::CopyPath,
        Self::CopyRelativePath,
        Self::RevealInExplorer,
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
            8 => Some(Self::CloseToLeft),
            9 => Some(Self::TogglePin),
            10 => Some(Self::Rename),
            11 => Some(Self::SplitDown),
            12 => Some(Self::MoveToNewWindow),
            13 => Some(Self::CopyRelativePath),
            _ => None,
        }
    }

    /// Returns the localized label for this menu entry.
    pub(crate) fn label(self) -> String {
        crate::workbench_app::i18n::tr(match self {
            Self::Close => "editor-tab-menu-close",
            Self::CloseOthers => "editor-tab-menu-close-others",
            Self::CloseToRight => "editor-tab-menu-close-right",
            Self::CloseToLeft => "editor-tab-menu-close-left",
            Self::CloseSaved => "editor-tab-menu-close-saved",
            Self::CloseAll => "editor-tab-menu-close-all",
            Self::TogglePin => "editor-tab-menu-toggle-pin",
            Self::Rename => "editor-tab-menu-rename",
            Self::OpenInSecondarySplit => "editor-tab-menu-split-right",
            Self::SplitDown => "editor-tab-menu-split-down",
            Self::MoveToNewWindow => "editor-tab-menu-move-window",
            Self::CopyPath => "editor-tab-menu-copy-path",
            Self::CopyRelativePath => "editor-tab-menu-copy-rel",
            Self::RevealInExplorer => "editor-tab-menu-reveal",
        })
    }

    /// Returns the `IntelliJ` IDEA Windows shortcut hint displayed beside this entry.
    pub(crate) const fn shortcut(self) -> &'static str {
        match self {
            Self::Close => "Ctrl+F4",
            Self::Rename => "Shift+F6",
            _ => "",
        }
    }

    /// Returns the open content-addressed `KodeIcon` source accompanying this entry.
    pub(crate) const fn icon_source(self) -> IconSource {
        match self {
            Self::Close | Self::CloseOthers => KodeIcon::Close.source(),
            Self::CloseToRight => KodeIcon::ArrowRight.source(),
            Self::CloseToLeft => KodeIcon::ArrowLeft.source(),
            Self::CloseSaved => KodeIcon::File.source(),
            Self::CloseAll => KodeIcon::Trash.source(),
            Self::TogglePin => KodeIcon::Pin.source(),
            Self::Rename => KodeIcon::Rename.source(),
            Self::OpenInSecondarySplit => KodeIcon::DiffSideBySide.source(),
            Self::SplitDown => KodeIcon::DiffTopBottom.source(),
            Self::MoveToNewWindow => KodeIcon::Project.source(),
            Self::CopyPath | Self::CopyRelativePath => KodeIcon::CopyPath.source(),
            Self::RevealInExplorer => KodeIcon::FolderOpen.source(),
        }
    }

    /// Returns whether this entry requires a filesystem path (disabled on Untitled tabs)
    /// or is unavailable on transient Diff tabs.
    pub(crate) fn is_enabled(self, state: &TabContextMenuState) -> bool {
        if state.is_diff {
            return match self {
                Self::CopyPath | Self::CopyRelativePath | Self::RevealInExplorer => {
                    !state.target_path.trim().is_empty()
                }
                Self::Close
                | Self::CloseOthers
                | Self::CloseAll
                | Self::OpenInSecondarySplit
                | Self::SplitDown => state.target_view.is_some(),
                Self::CloseToRight
                | Self::CloseToLeft
                | Self::CloseSaved
                | Self::TogglePin
                | Self::Rename
                | Self::MoveToNewWindow => false,
            };
        }
        match self {
            Self::CopyPath | Self::CopyRelativePath | Self::RevealInExplorer | Self::Rename => {
                !state.target_path.trim().is_empty()
            }
            _ => state.target_view.is_some(),
        }
    }

    /// Returns whether a grouping separator precedes this entry.
    pub(crate) const fn has_separator_before(self) -> bool {
        matches!(
            self,
            Self::TogglePin | Self::OpenInSecondarySplit | Self::CopyPath
        )
    }
}

/// Live presentation state for the tab right-click context menu overlay.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TabContextMenuState {
    pub(crate) open: bool,
    pub(crate) is_diff: bool,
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
            is_diff: false,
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
        self.is_diff = false;
        self.target_view = Some(view_id);
        self.target_group = group;
        self.target_path = target_path.into();
        self.anchor_pos = anchor_pos;
    }

    /// Opens the menu bound to the active transient Diff tab and its repository-relative path.
    pub(crate) fn open_diff_at(
        &mut self,
        target_path: impl Into<String>,
        anchor_pos: Option<(f32, f32)>,
    ) {
        self.open = true;
        self.is_diff = true;
        self.target_view = Some(ViewId::new(DIFF_TAB_MENU_VIEW_RAW));
        self.target_group = EditorGroupId::Primary;
        self.target_path = target_path.into();
        self.anchor_pos = anchor_pos;
    }

    /// Closes the menu and clears all captured target metadata.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.is_diff = false;
        self.target_view = None;
        self.target_path.clear();
        self.anchor_pos = None;
    }

    /// Returns whether the overlay has an active tab target and should render.
    pub(crate) const fn is_open(&self) -> bool {
        self.open && self.target_view.is_some()
    }
}

/// Route bindings wired for each tab context menu entry.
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
    pub(crate) close_to_left: Option<BoundAction>,
    pub(crate) toggle_pin: Option<BoundAction>,
    pub(crate) rename: Option<BoundAction>,
    pub(crate) split_down: Option<BoundAction>,
    pub(crate) move_to_new_window: Option<BoundAction>,
    pub(crate) copy_relative_path: Option<BoundAction>,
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
            TabContextMenuAction::CloseToLeft => self.close_to_left,
            TabContextMenuAction::TogglePin => self.toggle_pin,
            TabContextMenuAction::Rename => self.rename,
            TabContextMenuAction::SplitDown => self.split_down,
            TabContextMenuAction::MoveToNewWindow => self.move_to_new_window,
            TabContextMenuAction::CopyRelativePath => self.copy_relative_path,
        }
    }
}

/// Builds the declarative `kpui::kit::ContextMenuPopup` model for the current tab target.
pub(crate) fn build_tab_menu_popup(state: &TabContextMenuState) -> ContextMenuPopup {
    let mut entries = Vec::with_capacity(TabContextMenuAction::ALL.len() + 3);
    for action in TabContextMenuAction::ALL {
        if action.has_separator_before() {
            entries.push(MenuEntry::separator());
        }
        let mut entry = MenuEntry::item(action.raw(), action.label())
            .with_enabled(action.is_enabled(state));
        if !action.shortcut().is_empty() {
            entry = entry.with_shortcut(action.shortcut());
        }
        entries.push(entry);
    }
    ContextMenuPopup::new(entries).with_a11y_name("Tab Context Menu")
}

/// Computes a viewport-clamped logical origin via `kpui::kit::DropdownAnchor::solve`.
///
/// Uses the exact `TAB_MENU_WIDTH_PX` x `TAB_MENU_HEIGHT_PX` card reservation (slightly taller
/// than `ContextMenuPopup::estimate_height_px`) so scaled menu borders never clip at the bottom.
pub(crate) fn clamp_menu_origin(
    anchor_pos: Option<(f32, f32)>,
    viewport: Size<Px>,
    scale_factor: f64,
) -> Point<Px> {
    let _ = scale_factor;
    let (raw_x, raw_y) = match anchor_pos {
        Some((x, y)) if x.is_finite() && y.is_finite() => (x, y),
        _ => (0.0, 32.0),
    };
    let vp_rect = Rect::from_xywh(
        0.0,
        0.0,
        viewport.width.0.max(0.0),
        viewport.height.0.max(0.0),
    );
    DropdownAnchor::solve(
        Rect::from_xywh(raw_x, raw_y, 0.0, 0.0),
        Size::new(Px(TAB_MENU_WIDTH_PX), Px(TAB_MENU_HEIGHT_PX)),
        vp_rect,
        Px(0.0),
        Px(8.0),
    )
    .origin
}

/// Applies the clamped menu origin through `kpui::kit::Anchored`.
fn apply_menu_origin(
    writer: &mut SlotWriter,
    anchor_pos: Option<(f32, f32)>,
    viewport: Size<Px>,
    scale_factor: f64,
) {
    let origin = clamp_menu_origin(anchor_pos, viewport, scale_factor);
    Anchored::apply_offset(writer, origin.x.0, origin.y.0);
}

/// Emits the tab right-click context menu overlay backed by `kpui::kit::ContextMenuPopup`.
///
/// Preserves per-row `KodeIcon` artwork, right-aligned shortcut spacing, and `Command::Noop`
/// click absorption on disabled entries while exposing `SemanticRole::Menu`/`MenuItem` metadata.
pub(crate) fn emit_tab_context_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &TabContextMenuState,
    bindings: TabContextMenuBindings,
) {
    if !state.is_open() {
        return;
    }
    let popup = build_tab_menu_popup(state);
    let dismiss = bindings
        .dismiss
        .unwrap_or_else(|| command_action(context, Command::CloseOverlays));
    writer.begin_container(
        TAB_MENU_SCRIM_KEY,
        context.styles.shell.controls.popup_scrim,
    );
    writer.on_click(dismiss);
    writer.begin_container(TAB_MENU_CARD_KEY, context.styles.shell.controls.menu);
    writer.a11y(SemanticRole::Menu, popup.a11y_name());
    apply_menu_origin(
        writer,
        state.anchor_pos,
        context.viewport,
        context.shell.scale_factor,
    );
    writer.on_click(command_action(context, Command::Noop));
    for (idx, entry) in popup.entries().iter().enumerate() {
        match entry {
            MenuEntry::Separator => {
                let sep_key = key("kode/editor/tab-menu/sep").child(idx as u64);
                writer.begin_container(sep_key, context.styles.shell.editor.tab_accent_idle);
                writer.end();
            }
            MenuEntry::Item { .. } => {
                emit_menu_row(writer, context, bindings, idx as u64, entry);
            }
            _ => {}
        }
    }
    writer.end();
    writer.end();
}

/// Emits one accessible menu row with icon, spacer-aligned shortcut, and disabled state flags.
fn emit_menu_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    bindings: TabContextMenuBindings,
    slot_index: u64,
    entry: &MenuEntry,
) {
    let MenuEntry::Item {
        id,
        label,
        shortcut,
        enabled,
        danger,
    } = entry
    else {
        return;
    };
    let action = TabContextMenuAction::from_raw(*id);
    let enabled = *enabled;
    let danger = *danger;
    let row = TAB_MENU_CARD_KEY.child(10 + slot_index);
    let fg = if !enabled {
        context.styles.text.dim
    } else if danger {
        context.styles.text.error
    } else {
        context.styles.text.body
    };
    let icon_fg = if enabled { context.styles.text.muted } else { context.styles.text.dim };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    writer.a11y(SemanticRole::MenuItem, label);
    if !enabled {
        writer.a11y_value("disabled");
        writer.set_disabled(true);
    } else if danger {
        writer.a11y_value("danger");
    }
    if enabled && let Some(act) = action && let Some(bound) = bindings.action_for(act) {
        writer.on_click(bound);
    } else {
        writer.on_click(command_action(context, Command::Noop));
    }
    if let Some(act) = action {
        writer.icon_source(row.child(1), act.icon_source(), icon_fg);
    }
    writer.text_styled(row.child(2), fg, label);
    spacer(writer, context, row.child(3));
    if let Some(hint) = shortcut.as_deref() {
        writer.text_styled(row.child(4), context.styles.text.dim, hint);
    }
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_actions_round_trip_and_expose_idea_shortcuts() {
        assert_eq!(TabContextMenuAction::Close.shortcut(), "Ctrl+F4");
        assert_eq!(TabContextMenuAction::Rename.shortcut(), "Shift+F6");
        for action in TabContextMenuAction::ALL {
            assert_eq!(TabContextMenuAction::from_raw(action.raw()), Some(action));
        }
        assert_eq!(TabContextMenuAction::from_raw(99), None);
    }

    #[test]
    fn state_open_close_and_path_enablement() {
        let mut state = TabContextMenuState::closed();
        assert!(!state.is_open());
        state.open_at(
            ViewId::new(7),
            EditorGroupId::Secondary,
            "src/main.rs",
            Some((120.0, 48.0)),
        );
        assert!(state.is_open());
        assert!(TabContextMenuAction::CopyPath.is_enabled(&state));
        assert!(TabContextMenuAction::CopyRelativePath.is_enabled(&state));
        assert!(TabContextMenuAction::Rename.is_enabled(&state));
        state.open_at(ViewId::new(8), EditorGroupId::Primary, "", None);
        assert!(!TabContextMenuAction::CopyPath.is_enabled(&state));
        assert!(!TabContextMenuAction::Rename.is_enabled(&state));
        assert!(TabContextMenuAction::TogglePin.is_enabled(&state));
        state.close();
        assert!(!state.is_open());
    }

    #[test]
    fn clamp_menu_origin_keeps_card_inside_viewport() {
        let vp = Size::new(Px(1280.0), Px(720.0));
        let edge = clamp_menu_origin(Some((1250.0, 700.0)), vp, 1.0);
        assert!(edge.x.0 >= 0.0 && edge.y.0 >= 0.0);
        assert!(edge.x.0 + TAB_MENU_WIDTH_PX <= vp.width.0 + 0.5);
        assert!(edge.y.0 + TAB_MENU_HEIGHT_PX <= vp.height.0 + 0.5);
    }
}

#[cfg(test)]
#[path = "tab_menu/w9_tests.rs"]
mod w9_tests;
