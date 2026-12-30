// @author kongweiguang
#![deny(unsafe_code)]

//! The expanding desktop menu bar and its lightweight command dropdowns.

mod availability;
mod items;

use kpui::prelude::{
    BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter,
};

use self::availability::unavailable_reason;
use self::items::{MenuItemAction, menu_icon, menu_items};
use crate::workbench_app::emit::common::{RenderContext, command_action, key};
use crate::workbench_app::geometry::TOP_BAR;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{Command, WindowAction};
use crate::workbench_app::shell_state::{DockArea, MenuBarAction, TopLevelMenu};
use crate::workbench_app::theme::UiTheme;

const OVERFLOW_ACTION: u64 = MenuBarAction::ToggleOverflow.raw();
const MENU_BUTTON_WIDTH_PX: f32 = crate::workbench_app::chrome::layout::TOPBAR_MENU_BUTTON_WIDTH_PX;
const MENU_BUTTON_GAP_PX: f32 = 2.0;
const OVERFLOW_BUTTON_WIDTH_PX: f32 = 32.0;
const LEADING_MENU_GAP_PX: f32 = 4.0;
const TRAILING_CONTROLS_RESERVE_PX: f32 = 220.0;
const MENU_BUTTON_HEIGHT_PX: f32 = 28.0;

/// Applies the shared 28px menu-item height so labels stay centered in the 40px topbar.
fn apply_menu_button_height(writer: &mut SlotWriter) {
    if let Ok(over) = LayoutOverride::new_checked(
        0.0,
        MENU_BUTTON_HEIGHT_PX,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(over);
    }
}

/// Emits the horizontal top-level menu labels while the hamburger bar is expanded.
pub(crate) fn emit_topbar_bar(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.menu_bar.expanded {
        return;
    }
    let visible_count = visible_menu_count(context.viewport.width.0);
    let active = context.shell.menu_bar.active_menu_index;
    let node = key("kode/topbar/menu-bar");
    writer.container(node, context.styles.shell.frame.topbar_menu_bar, |writer| {
        for menu in TopLevelMenu::ALL.into_iter().take(visible_count) {
            let index = menu.index();
            let label = tr(menu.label_key());
            let button = node.child(u64::from(index));
            let style = if active == index {
                context.styles.shell.frame.topbar_menu_active
            } else {
                context.styles.shell.frame.topbar_menu
            };
            writer.begin_container(button, style);
            apply_menu_button_height(writer);
            let action = context
                .routes
                .top_menu
                .bind(MenuBarAction::SelectTopLevel(index).raw());
            writer.on_click(action);
            writer.on_pointer_enter(action);
            writer.a11y(SemanticRole::MenuItem, &label);
            writer.text_styled(button.child(1), menu_label_style(context), &label);
            writer.end();
        }
        if visible_count < TopLevelMenu::ALL.len() {
            emit_overflow_button(writer, context, node.child(20));
        }
    });
}

/// Calculates the largest leading menu-label set that fits beside reserved caption controls.
#[must_use]
pub(crate) fn visible_menu_count(viewport_width: f32) -> usize {
    let available = viewport_width
        - crate::theme::metrics::STRIPE_W
        - LEADING_MENU_GAP_PX
        - TRAILING_CONTROLS_RESERVE_PX;
    (1..=TopLevelMenu::ALL.len())
        .rev()
        .find(|count| {
            let labels = *count as f32 * MENU_BUTTON_WIDTH_PX
                + count.saturating_sub(1) as f32 * MENU_BUTTON_GAP_PX;
            let overflow = if *count < TopLevelMenu::ALL.len() {
                MENU_BUTTON_GAP_PX + OVERFLOW_BUTTON_WIDTH_PX
            } else {
                0.0
            };
            labels + overflow <= available
        })
        .unwrap_or(1)
}

/// Emits a compact overflow list or the selected top-level dropdown below the expanded bar.
pub(crate) fn emit_dropdown(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.menu_bar.expanded {
        return;
    }
    let scrim = key("kode/topbar/menu-bar/scrim");
    let menu_node = key("kode/popup/menu");
    let dismiss = command_action(context, Command::CloseOverlays);

    // The backdrop starts below the 40px topbar so every top-level menu label stays
    // hoverable and clickable while a dropdown is open (E0-008 root cause).  The card
    // is a sibling overlay positioned by its own anchored style margins, not a child
    // of the scrim, so it also cannot inherit the scrim's dismiss hit region.
    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    crate::workbench_app::emit::overlays::mark_scrim_a11y(writer);
    if let Ok(over) = LayoutOverride::new_checked(
        context.viewport.width.0,
        (context.viewport.height.0 - TOP_BAR).max(0.0),
        0.0,
        TOP_BAR,
        LayoutOverrideFlags::FIXED_W
            | LayoutOverrideFlags::FIXED_H
            | LayoutOverrideFlags::OVERLAY_OFFSET,
    ) {
        writer.set_layout_override(over);
    }
    writer.on_click(dismiss);
    writer.end();

    writer.begin_container(menu_node, context.styles.shell.controls.popup_anchor_menu);
    writer.on_click(command_action(context, Command::Noop));
    if context.shell.menu_bar.overflow_open {
        emit_overflow_items(writer, context, menu_node);
    } else {
        let selected = TopLevelMenu::from_index(context.shell.menu_bar.active_menu_index)
            .unwrap_or(TopLevelMenu::File);
        emit_selected_menu(writer, context, menu_node, selected);
    }
    writer.end();
}

/// Emits the rightmost `»` button and its localized accessible name.
fn emit_overflow_button(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    writer.begin_container(node, context.styles.shell.frame.topbar_menu);
    apply_menu_button_height(writer);
    writer.on_click(context.routes.top_menu.bind(OVERFLOW_ACTION));
    let label = tr("menubar-overflow-a11y");
    writer.a11y(SemanticRole::Button, &label);
    writer.text_static(node.child(1), menu_label_style(context), "»");
    writer.end();
}

/// Keeps focused menu labels on body ink and unfocused labels readable but dimmer.
fn menu_label_style(context: &RenderContext<'_>) -> kpui::prelude::StyleId {
    if context.shell.window_focused {
        context.styles.text.body
    } else {
        context.styles.text.muted
    }
}

/// Emits menu names hidden after the largest fitting leading run.
fn emit_overflow_items(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let visible_count = visible_menu_count(context.viewport.width.0);
    for menu in TopLevelMenu::ALL.into_iter().skip(visible_count) {
        let label = tr(menu.label_key());
        let row = node.child(100 + u64::from(menu.index()));
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        writer.on_click(
            context
                .routes
                .top_menu
                .bind(MenuBarAction::SelectTopLevel(menu.index()).raw()),
        );
        writer.a11y(SemanticRole::MenuItem, &label);
        writer.icon_source(
            row.child(1),
            menu_icon(menu).source(),
            context.styles.text.muted,
        );
        writer.text_styled(row.child(2), context.styles.text.body, &label);
        writer.end();
    }
}

/// Emits all command rows for the currently selected top-level menu.
fn emit_selected_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    menu: TopLevelMenu,
) {
    for (index, entry) in menu_items(menu).iter().copied().enumerate() {
        let row = node.child(200 + index as u64 * 2);
        if entry.separator_before {
            let separator = node.child(201 + index as u64 * 2);
            writer.begin_container(separator, context.styles.shell.controls.menu_separator);
            writer.end();
        }
        let label = if matches!(entry.action, MenuItemAction::Theme) {
            let key = if context.shell.theme == UiTheme::Dark {
                "cmd-theme-switch-light"
            } else {
                "cmd-theme-switch-dark"
            };
            tr(key)
        } else {
            tr(entry.label_key)
        };
        let reason = unavailable_reason(context, entry.action);
        writer.begin_container(row, context.styles.shell.controls.menu_item);
        if reason.is_some() {
            writer.set_disabled(true);
        } else {
            writer.on_click(bind_action(context, entry.action));
        }
        writer.a11y(SemanticRole::MenuItem, &label);
        writer.icon_source(row.child(1), entry.icon.source(), context.styles.text.muted);
        writer.text_styled(row.child(2), context.styles.text.body, &label);
        let trailing = reason.as_deref().unwrap_or(entry.shortcut);
        if !trailing.is_empty() {
            let fitted = bounded_menu_trailing(&label, trailing);
            writer.begin_container(row.child(3), context.styles.shell.frame.spacer);
            writer.end();
            writer.text_styled(row.child(4), context.styles.text.dim, &fitted);
        }
        writer.end();
    }
}

/// Bounds trailing menu hints or disabled reasons to fit `MENU_MAX_W` with crisp right padding.
///
/// The dropdown card clips overflow at `MENU_MAX_W` (`296px`). Measuring against the remaining
/// inner width prevents long unavailable reasons from colliding with the right menu border while
/// leaving standard shortcut labels untouched.
fn bounded_menu_trailing(label: &str, trailing: &str) -> String {
    if trailing.is_empty() {
        return String::new();
    }
    let font_px = crate::workbench_app::chrome::tokens::font_scale().sm().0;
    // MENU_MAX_W minus card border (2), card padding (12), row padding (20), icon (16), gaps (24), and safety (12).
    let inner_budget = crate::workbench_app::chrome::tokens::MENU_MAX_W.0 - 86.0;
    let label_w = crate::workbench_app::font_metrics::text_width_px(label, font_px);
    let max_trailing_w = (inner_budget - label_w).max(48.0);
    crate::workbench_app::font_metrics::truncate_prefix_with_ellipsis(
        trailing,
        max_trailing_w,
        font_px,
    )
}

/// Resolves one menu item's typed destination without hiding missing commands behind no-ops.
fn bind_action(context: &RenderContext<'_>, action: MenuItemAction) -> BoundAction {
    match action {
        MenuItemAction::Command(command) => command_action(context, command),
        MenuItemAction::MenuBar(menu_action) => context.routes.top_menu.bind(menu_action.raw()),
        MenuItemAction::Panel(DockArea::Left, panel) => {
            context.routes.toggle_left.bind(panel.raw())
        }
        MenuItemAction::Panel(DockArea::Right, panel) => {
            context.routes.toggle_right.bind(panel.raw())
        }
        MenuItemAction::Panel(DockArea::Bottom, panel) => {
            context.routes.toggle_bottom.bind(panel.raw())
        }
        MenuItemAction::Theme => {
            let target = if context.shell.theme == UiTheme::Dark {
                UiTheme::Light
            } else {
                UiTheme::Dark
            };
            context.routes.set_theme.bind(target.raw())
        }
        MenuItemAction::CloseWindow => context.routes.window_action.bind(WindowAction::Close.raw()),
        MenuItemAction::Shortcuts => context.routes.w10.open_shortcuts_modal.bind(0),
        MenuItemAction::BranchWorktrees => context.routes.extra_w9.branch_worktrees.bind(0),
    }
}

#[cfg(test)]
#[path = "topbar_menu/tests_b3.rs"]
mod b3_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps at least File and an overflow affordance while compact widths hide trailing labels.
    #[test]
    fn menu_bar_overflow_preserves_order_and_compact_fallback() {
        assert_eq!(visible_menu_count(1280.0), 7);
        assert!(visible_menu_count(640.0) < 7);
        assert!(visible_menu_count(320.0) >= 1);
        assert_eq!(TopLevelMenu::ALL[0], TopLevelMenu::File);
        assert_eq!(TopLevelMenu::ALL[6], TopLevelMenu::Help);
    }

    /// Every expanded menu entry resolves to a live command or menu-bar action.
    #[test]
    fn menu_bar_has_zero_dead_items_across_all_seven_menus() {
        assert_eq!(TopLevelMenu::ALL.len(), 7);
        for menu in TopLevelMenu::ALL {
            let entries = menu_items(menu);
            assert!(
                !entries.is_empty(),
                "{menu:?} must expose at least one item"
            );
            for entry in entries {
                assert!(
                    !matches!(entry.action, MenuItemAction::Command(Command::Noop)),
                    "{menu:?} contains a Noop placeholder row"
                );
                assert!(!tr(entry.label_key).is_empty());
            }
        }
    }

    /// Long disabled reasons truncate with ellipsis while short shortcuts stay intact.
    #[test]
    fn menu_trailing_hint_bounds_long_reasons_and_preserves_shortcuts() {
        assert_eq!(bounded_menu_trailing("Settings", "Ctrl+Alt+S"), "Ctrl+Alt+S");
        let reason = "Active document state is unavailable";
        let fitted = bounded_menu_trailing("Save All", reason);
        assert!(fitted.ends_with('…'), "expected ellipsis truncation, got {fitted}");
        let font_px = crate::workbench_app::chrome::tokens::font_scale().sm().0;
        let used = crate::workbench_app::font_metrics::text_width_px("Save All", font_px)
            + crate::workbench_app::font_metrics::text_width_px(&fitted, font_px);
        assert!(used <= crate::workbench_app::chrome::tokens::MENU_MAX_W.0 - 85.0);
    }

    #[test]
    fn dropdown_scrim_exposes_region_role_not_button() {
        use kpui::prelude::{HeadlessHost, Px, Size, WindowId};
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            crate::workbench_app::shell_state::SettingsState::default(),
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
            env!("CARGO_MANIFEST_DIR"),
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        session
            .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::TogglePopup(
                crate::workbench_app::shell_state::PopupKind::Menu,
            ))
            .unwrap_or_else(|e| panic!("open menu: {e}"));
        let scrim = key("kode/topbar/menu-bar/scrim");
        let overlay = session.scopes.overlay;
        let kernel = session.runtime.kernel();
        let idx = kernel
            .committed_scope_slots(overlay)
            .unwrap_or(&[])
            .iter()
            .position(|slot| slot.key == scrim)
            .unwrap_or_else(|| panic!("missing topbar menu scrim"));
        let a11y = kernel.committed_a11y(overlay, idx as u32);
        assert_eq!(
            a11y.map(|(role, _)| role),
            Some(SemanticRole::Region),
            "topbar menu scrim must expose SemanticRole::Region, got {a11y:?}"
        );
    }
}
