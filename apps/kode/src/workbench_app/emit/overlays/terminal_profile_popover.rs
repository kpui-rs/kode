// @author kongweiguang
#![deny(unsafe_code)]

//! Floating shell profile dropdown popover anchored directly beneath the terminal `⌄` button.

use kpui::kit::Anchored;
use kpui::prelude::{
    LayoutOverride, LayoutOverrideFlags, NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter,
};

use super::super::bottom::{estimate_chip_width_px, visible_terminal_tabs_for_width};
use super::super::common::{RenderContext, command_action, key, spacer};
use super::context_menu::{estimate_menu_height, popup_origin_below};
use crate::icons::KodeIcon;
use crate::theme::metrics::{PANEL_GAP, RIGHT_DOCK, STRIPE_W, TOP_BAR};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::terminal_g1::{
    RAW_OPEN_TERMINAL_SETTINGS, RAW_PROFILE_BASE, RAW_TOGGLE_PROFILE_MENU,
};
use crate::workbench_app::shell_state::{
    DockArea, PanelId, STATUSBAR_HEIGHT_PX, split_bottom_height,
};

/// Compact floating card width accommodating shell icon, label, and default checkmark cleanly.
pub(crate) const POPOVER_WIDTH_PX: f32 = 248.0;
/// Height of the single-row terminal tool window header in logical pixels.
const HEADER_HEIGHT_PX: f32 = 30.0;
/// Vertical gap between the `⌄` trigger edge and the popover top edge.
const POPOVER_GAP_PX: f32 = 2.0;
/// Horizontal padding/gap inside the left header group matching `emit/bottom.rs`.
const HEADER_LEFT_PAD_PX: f32 = 12.0;
const HEADER_GROUP_GAP_PX: f32 = 6.0;
const HEADER_ICON_BTN_PX: f32 = 26.0;

/// Computes the clamped logical origin for the shell profile popover anchored beneath `⌄`.
#[must_use]
pub(crate) fn compute_profile_popover_origin(
    trigger: Rect<Px>,
    profile_count: usize,
    viewport: Size<Px>,
) -> Point<Px> {
    let est_h = estimate_menu_height(profile_count.max(1) + 1, 1);
    popup_origin_below(
        trigger,
        Size::new(Px(POPOVER_WIDTH_PX), Px(est_h)),
        viewport,
        POPOVER_GAP_PX,
    )
}

/// Estimates the logical screen rectangle of the `⌄` shell profile trigger in the header.
fn estimate_chevron_trigger_rect(context: &RenderContext<'_>) -> Rect<Px> {
    let area = context.shell.placement(PanelId::Terminal).zone.dock_area();
    let vw = context.viewport.width.0;
    let vh = context.viewport.height.0;
    let (dock_x, header_y) = match area {
        DockArea::Bottom => {
            let bottom_h = context
                .view
                .pane_heights
                .terminal_px
                .filter(|h| h.is_finite() && *h > 0.0)
                .map_or_else(
                    || split_bottom_height(vh, context.diff_toolbar),
                    |body_h| body_h + HEADER_HEIGHT_PX + 1.0,
                );
            let y = (vh - STATUSBAR_HEIGHT_PX - bottom_h).max(TOP_BAR);
            (STRIPE_W + PANEL_GAP, y)
        }
        DockArea::Left => (STRIPE_W + PANEL_GAP, TOP_BAR + PANEL_GAP),
        DockArea::Right => (
            (vw - STRIPE_W - PANEL_GAP - RIGHT_DOCK).max(STRIPE_W + PANEL_GAP),
            TOP_BAR + PANEL_GAP,
        ),
    };
    let rail_budget = match area {
        DockArea::Bottom => (vw - STRIPE_W * 2.0 - 278.0).max(88.0),
        DockArea::Left | DockArea::Right => 140.0,
    };
    let title = tr("terminal-title");
    let title_w: f32 = title
        .chars()
        .map(|ch| crate::workbench_app::font_metrics::ui_char_width_px(13.0, ch.is_ascii()))
        .sum();
    let sessions = &context.view.terminal.sessions;
    let (window, start_idx) = visible_terminal_tabs_for_width(sessions, rail_budget);
    let mut tabs_w = 0.0_f32;
    if !window.is_empty() {
        if start_idx > 0 {
            tabs_w += HEADER_ICON_BTN_PX + HEADER_GROUP_GAP_PX;
        }
        tabs_w += window
            .iter()
            .map(|tab| estimate_chip_width_px(&tab.label))
            .sum::<f32>();
        if start_idx + window.len() < sessions.len() {
            tabs_w += HEADER_ICON_BTN_PX + HEADER_GROUP_GAP_PX;
        }
        tabs_w += HEADER_GROUP_GAP_PX;
    }
    let trigger_x = dock_x
        + HEADER_LEFT_PAD_PX
        + title_w
        + HEADER_GROUP_GAP_PX
        + tabs_w
        + HEADER_ICON_BTN_PX
        + HEADER_GROUP_GAP_PX;
    let trigger_y = header_y + (HEADER_HEIGHT_PX - HEADER_ICON_BTN_PX) * 0.5;
    Rect {
        origin: Point::new(Px(trigger_x), Px(trigger_y)),
        size: Size::new(Px(HEADER_ICON_BTN_PX), Px(HEADER_ICON_BTN_PX)),
    }
}

/// Emits the floating shell profile popover when `profile_menu_open` is active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let screen = &context.view.terminal;
    if !screen.profile_menu_open {
        return;
    }
    let trigger = estimate_chevron_trigger_rect(context);
    let origin = compute_profile_popover_origin(
        trigger,
        screen.available_profiles.len(),
        context.viewport,
    );
    let scrim = key("kode/overlay/terminal_profile_popover/scrim");
    let card = key("kode/overlay/terminal_profile_popover/card");

    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(context.routes.terminal_g1.bind(RAW_TOGGLE_PROFILE_MENU));

    writer.begin_container(card, context.styles.shell.controls.menu);
    writer.on_click(command_action(context, Command::Noop));
    if let Ok(ov) = LayoutOverride::new_checked(
        POPOVER_WIDTH_PX,
        0.0,
        origin.x.0,
        origin.y.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::OVERLAY_OFFSET,
    ) {
        writer.set_layout_override(ov);
    } else {
        Anchored::apply_offset(writer, origin.x.0, origin.y.0);
    }
    writer.a11y(SemanticRole::Menu, &tr("terminal-profile-picker"));

    emit_profile_rows(writer, context, card, &screen.available_profiles, screen.active_profile_idx);

    let divider = card.child(90);
    writer.begin_container(divider, context.styles.shell.controls.menu_separator);
    writer.end();

    let settings_row = card.child(91);
    let settings_lbl = tr("terminal-profile-settings");
    writer.begin_container(settings_row, context.styles.shell.controls.menu_item);
    writer.on_click(context.routes.terminal_g1.bind(RAW_OPEN_TERMINAL_SETTINGS));
    writer.a11y(SemanticRole::MenuItem, &settings_lbl);
    writer.icon_source(
        settings_row.child(1),
        KodeIcon::Settings.source(),
        context.styles.text.muted,
    );
    writer.text_styled(settings_row.child(2), context.styles.text.body, &settings_lbl);
    writer.end();

    writer.end();
    writer.end();
}

/// Selects a crisp semantic icon for each discovered shell profile label.
fn shell_icon_for_label(label: &str) -> KodeIcon {
    let lower = label.to_ascii_lowercase();
    if lower.contains("git bash") || lower.contains("bash") || lower.contains("zsh") {
        KodeIcon::GitBranch
    } else if lower.contains("command prompt") || lower.contains("cmd") {
        KodeIcon::Code
    } else {
        KodeIcon::Terminal
    }
}

/// Emits discovered shell profile entries with icons and a checkmark on the active default row.
fn emit_profile_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    card: NodeKey,
    profiles: &[String],
    active_profile_idx: Option<usize>,
) {
    if profiles.is_empty() {
        let empty = card.child(10);
        let msg = tr("terminal-no-profiles");
        writer.begin_container(empty, context.styles.shell.controls.menu_item);
        writer.text_styled(empty.child(1), context.styles.text.dim, &msg);
        writer.end();
        return;
    }
    for (idx, label) in profiles.iter().enumerate() {
        let is_active = active_profile_idx == Some(idx);
        let row = card.child(10 + idx as u64);
        let row_style = if is_active {
            context.styles.shell.controls.menu_item_active
        } else {
            context.styles.shell.controls.menu_item
        };
        let fg = if is_active {
            context.styles.text.white
        } else {
            context.styles.text.body
        };
        let icon_fg = if is_active {
            context.styles.text.white
        } else {
            context.styles.text.muted
        };
        writer.begin_container(row, row_style);
        writer.on_click(
            context
                .routes
                .terminal_g1
                .bind(RAW_PROFILE_BASE + idx as u64),
        );
        writer.a11y(SemanticRole::MenuItem, label);
        writer.icon_source(row.child(1), shell_icon_for_label(label).source(), icon_fg);
        writer.text_styled(row.child(2), fg, label);
        if is_active {
            spacer(writer, context, row.child(3));
            writer.icon_source(row.child(4), KodeIcon::Check.source(), context.styles.text.white);
        }
        writer.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};
    use crate::workbench_app::{KodeWorkbench, WorkbenchApp};
    use kode_core::WorkbenchSettings;
    use kode_terminal::driver::TerminalTransport;
    use kpui::prelude::{AppRuntime, AppSetup, Application, HeadlessHost, ValueState, WindowId};
    use kpui::types::{Color, ScopeId};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// Minimal harness binding bottom and overlay regions for terminal header/popover tests.
    struct TerminalUiApp {
        inner: WorkbenchApp,
    }

    impl Application for TerminalUiApp {
        type State = ValueState<WorkbenchState>;
        type Message = WorkbenchMsg;
        type Routes = crate::workbench_app::messages::WorkbenchRoutes;

        fn initial_state(&self) -> Self::State {
            let mut state = <WorkbenchApp as Application>::initial_state(&self.inner);
            state.0.shell.bottom.open = true;
            state.0.shell.bottom.active = PanelId::Terminal;
            state.0.shell.active_input = ActiveInput::Terminal;
            state
        }

        fn register(
            &mut self,
            setup: &mut AppSetup<'_, Self::State, Self::Message>,
        ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
            <WorkbenchApp as Application>::register(&mut self.inner, setup)
        }

        fn emit(
            &self,
            state: &Self::State,
            routes: &Self::Routes,
            scope: ScopeId,
            writer: &mut SlotWriter,
        ) {
            <WorkbenchApp as Application>::emit(&self.inner, state, routes, scope, writer);
        }

        fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
            <WorkbenchApp as Application>::reducer()
        }
    }

    fn mount_terminal_ui() -> (
        AppRuntime<TerminalUiApp, HeadlessHost>,
        Rc<RefCell<KodeWorkbench>>,
        ScopeId,
        ScopeId,
        std::path::PathBuf,
    ) {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-w27-term-{}-{nonce}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let controller = Rc::new(RefCell::new(
            KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("controller init failed: {e}")),
        ));
        controller
            .borrow_mut()
            .terminal_slot_mut()
            .open(TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("loopback open failed: {e}"));
        let viewport = Size::new(Px(1280.0), Px(820.0));
        let scopes_cell = Rc::new(Cell::new(None));
        let app = TerminalUiApp {
            inner: WorkbenchApp::new(Rc::clone(&controller), &WorkbenchSettings::new())
                .with_host_context(viewport, Rc::new(Cell::new(viewport)), WindowId::INVALID)
                .with_regions(
                    Rc::clone(&scopes_cell),
                    std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
                ),
        };
        let mut runtime = AppRuntime::new(app, HeadlessHost::new(viewport))
            .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        let bottom = runtime
            .create_scope()
            .unwrap_or_else(|e| panic!("bottom scope failed: {e}"));
        let overlay = runtime
            .create_scope()
            .unwrap_or_else(|e| panic!("overlay scope failed: {e}"));
        runtime
            .bind_region(crate::workbench_app::regions::REGION_BOTTOM, bottom)
            .unwrap_or_else(|e| panic!("bind bottom failed: {e}"));
        runtime
            .bind_region(crate::workbench_app::regions::REGION_OVERLAY, overlay)
            .unwrap_or_else(|e| panic!("bind overlay failed: {e}"));
        let dummy = ScopeId::INVALID;
        scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
            root: dummy,
            topbar: dummy,
            left: dummy,
            editor: dummy,
            bottom,
            right: dummy,
            status: dummy,
            overlay,
        }));
        runtime.set_palette(crate::workbench_app::theme::palette_for_preset(
            crate::theme::KodeThemeId::default(),
        ));
        runtime
            .dispatch_message(WorkbenchMsg::Noop)
            .unwrap_or_else(|e| panic!("noop failed: {e}"));
        runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed: {e}"));
        (runtime, controller, bottom, overlay, dir)
    }

    #[test]
    fn compute_profile_popover_origin_anchors_below_trigger_and_clamps() {
        let trigger = Rect {
            origin: Point::new(Px(160.0), Px(560.0)),
            size: Size::new(Px(26.0), Px(26.0)),
        };
        let origin = compute_profile_popover_origin(trigger, 4, Size::new(Px(1280.0), Px(820.0)));
        assert_eq!(origin.x.0, 160.0);
        assert_eq!(origin.y.0, 588.0);

        // Near bottom edge flips upward cleanly without clipping off-screen.
        let low = Rect {
            origin: Point::new(Px(1200.0), Px(780.0)),
            size: Size::new(Px(26.0), Px(26.0)),
        };
        let vp = Size::new(Px(1280.0), Px(820.0));
        let est_h = estimate_menu_height(5, 1);
        let max_bottom = vp.height.0
            - crate::workbench_app::chrome::tokens::STATUS_HEIGHT
            - kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
        let clamped = compute_profile_popover_origin(low, 4, vp);
        assert!(clamped.x.0 + POPOVER_WIDTH_PX <= vp.width.0 - kpui::kit::DEFAULT_POPOVER_MARGIN_PX + 0.01);
        assert!(clamped.y.0 < low.origin.y.0);
        assert!(clamped.y.0 + est_h <= max_bottom + 0.01);
    }

    #[test]
    fn unsplit_terminal_has_no_sub_header_and_active_tab_shows_2px_accent_underline() {
        let (runtime, _controller, bottom, _overlay, dir) = mount_terminal_ui();
        let slots = runtime
            .kernel()
            .committed_scope_slots(bottom)
            .unwrap_or_else(|| panic!("missing bottom slots"));
        let root = NodeKey::from_str("kode/terminal/root");
        // No inline profile strip bar (`root.child(5)`) and no split pane header (`grid.child(500)`).
        assert!(!slots.iter().any(|s| s.key == root.child(5)));
        assert!(!slots.iter().any(|s| s.key == root.child(2).child(500)));

        // Single-row header carries `+` (7) and `v` (13) on the left, `Search` (12), `Split` (10),
        // `More` (9), and `Hide` (14) on the right, and omits standalone Split Down / Trash / Refresh.
        let header = NodeKey::from_str("kode/bottom").child(2);
        for required in [7_u64, 13, 12, 10, 9, 14] {
            assert!(
                slots.iter().any(|s| s.key == header.child(required)),
                "missing header control child {required}"
            );
        }
        for removed in [11_u64, 17, 18] {
            assert!(
                !slots.iter().any(|s| s.key == header.child(removed)),
                "header control child {removed} should be moved to More menu"
            );
        }

        // Active session tab carries a crisp 2px bottom accent underline.
        let tab_rail = header.child(6);
        let active_tab = slots
            .iter()
            .find(|s| s.key == tab_rail.child(101))
            .unwrap_or_else(|| panic!("missing active terminal tab"));
        let entry = runtime
            .style_table()
            .get(active_tab.style)
            .unwrap_or_else(|e| panic!("tab style lookup failed: {e}"));
        assert_eq!(entry.paint().border_widths().bottom.0, 2.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_popover_renders_floating_card_active_blue_row_divider_and_opens_settings() {
        let (mut runtime, controller, bottom, overlay, dir) = mount_terminal_ui();
        runtime
            .dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_TOGGLE_PROFILE_MENU))
            .unwrap_or_else(|e| panic!("toggle profile menu failed: {e}"));
        runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

        // Inline body strip remains absent even when the floating popover is open.
        let bottom_slots = runtime
            .kernel()
            .committed_scope_slots(bottom)
            .unwrap_or_else(|| panic!("missing bottom slots"));
        assert!(!bottom_slots.iter().any(|s| s.key == NodeKey::from_str("kode/terminal/root").child(5)));

        let overlay_slots = runtime
            .kernel()
            .committed_scope_slots(overlay)
            .unwrap_or_else(|| panic!("missing overlay slots"));
        let card = NodeKey::from_str("kode/overlay/terminal_profile_popover/card");
        assert!(overlay_slots.iter().any(|s| s.key == card));
        assert!(overlay_slots.iter().any(|s| s.key == card.child(90)));
        assert!(overlay_slots.iter().any(|s| s.key == card.child(91)));

        let active_row = overlay_slots
            .iter()
            .find(|s| s.key == card.child(10))
            .unwrap_or_else(|| panic!("missing first profile row"));
        let palette = crate::workbench_app::theme::palette_for_preset(
            crate::theme::KodeThemeId::default(),
        );
        let bg = runtime
            .style_table()
            .get(active_row.style)
            .unwrap_or_else(|e| panic!("active row style failed: {e}"))
            .paint()
            .background()
            .resolve(&palette)
            .unwrap_or_else(|e| panic!("active row bg resolve failed: {e}"));
        assert_ne!(bg, Color::TRANSPARENT, "active shell row must have solid accent highlight");

        // Clicking Settings closes the popover and opens Settings directly on ToolsTerminal.
        runtime
            .dispatch_message(WorkbenchMsg::TerminalG1Action(RAW_OPEN_TERMINAL_SETTINGS))
            .unwrap_or_else(|e| panic!("open terminal settings failed: {e}"));
        assert!(!controller.borrow().terminal_slot().is_profile_menu_open());
        let state = runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        assert!(state.0.shell.settings_open);
        assert_eq!(state.0.shell.settings_category, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
