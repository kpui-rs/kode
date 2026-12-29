// @author kongweiguang

//! Dual 40px tool stripes enforcing the canonical Kode v5 button set (zero placeholders).

use crate::icons::KodeIcon;
use kpui::prelude::{SemanticRole, SlotWriter};

use super::common::{RenderContext, icon_button_a11y, key, panel_action};
use crate::workbench_app::chrome::tokens::TAB_DIRTY_DOT_PX;
use crate::workbench_app::geometry::{PANEL_GAP, STATUS_HEIGHT, STRIPE_BTN, TOP_BAR};
use crate::workbench_app::shell_state::{PanelId, StripeZone};

/// Canonical panel lists for each zone: right stripe holds ONLY Structure and Notifications.
pub(crate) fn zone_panels(zone: StripeZone) -> &'static [PanelId] {
    match zone {
        StripeZone::LeftTop => &[PanelId::Project, PanelId::Commit, PanelId::Search],
        StripeZone::LeftBottom => &[PanelId::Git, PanelId::Terminal, PanelId::Problems],
        StripeZone::RightTop => &[PanelId::Outline, PanelId::Notifications],
        StripeZone::RightBottom => &[],
    }
}

/// Emits the left physical stripe and its top/bottom zones.
pub(crate) fn emit_left(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_stripe(writer, context, true);
}

/// Emits the right physical stripe and its top/bottom zones.
pub(crate) fn emit_right(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_stripe(writer, context, false);
}

/// Emits one stripe; the single boolean only selects its physical side.
fn emit_stripe(writer: &mut SlotWriter, context: &RenderContext<'_>, left: bool) {
    let zones = if left {
        [StripeZone::LeftTop, StripeZone::LeftBottom]
    } else {
        [StripeZone::RightTop, StripeZone::RightBottom]
    };
    let (stripe_key, stripe_label_key) = if left {
        ("kode/stripe/left", "common-stripe-left-toolbar")
    } else {
        ("kode/stripe/right", "common-stripe-right-toolbar")
    };
    let stripe_label = crate::workbench_app::i18n::tr(stripe_label_key);
    writer.begin_container(key(stripe_key), context.styles.shell.frame.stripe);
    writer.a11y(SemanticRole::Toolbar, &stripe_label);
    for zone in zones {
        emit_zone(writer, context, zone);
    }
    writer.end();
}

/// Emits one height-constrained stripe zone and its optional overflow trigger.
fn emit_zone(writer: &mut SlotWriter, context: &RenderContext<'_>, zone: StripeZone) {
    let panels: Vec<PanelId> = zone_panels(zone)
        .iter()
        .copied()
        .filter(|panel| !context.shell.placement(*panel).hidden)
        .collect();
    let available = zone_height(context.viewport.height.0, zone);
    let (visible, overflow) = visible_button_count(panels.len(), available);
    writer.container(
        zone_key(zone),
        context.styles.shell.frame.stripe_zone,
        |writer| {
            for panel in panels.into_iter().take(visible) {
                let active = context.shell.is_active(panel);
                let style = if active {
                    context.styles.shell.frame.stripe_button_active
                } else {
                    context.styles.shell.frame.stripe_button
                };
                // One inheriting ink style keeps active/inactive icons sized to `STRIPE_ICON_PX`
                // and inherits the button's theme-correct foreground in both Dark and Light.
                let icon_style = context.styles.shell.frame.stripe_icon;
                let btn_key = super::common::panel_key(panel);
                writer.begin_container(btn_key, style);
                writer.on_click(panel_action(context, panel));
                writer.on_secondary_click(context.routes.w10.open_stripe_menu.bind(panel.raw()));
                let panel_label = panel.label();
                writer.a11y(SemanticRole::ToggleButton, &panel_label);
                writer.icon_source(btn_key.child(1), panel.icon_source(), icon_style);
                if panel_has_status_dot(context, panel) {
                    // Use parent-relative LOCAL_OFFSET so the dot stays clipped at top-right
                    // without floating to the viewport origin or shifting the centered icon.
                    writer.begin_container(
                        btn_key.child(2),
                        context.styles.shell.editor.tab_dirty_dot,
                    );
                    let dot_x = (STRIPE_BTN - TAB_DIRTY_DOT_PX - 3.0).max(0.0);
                    let _ = kpui::kit::LocalOffset::apply_box(
                        writer,
                        dot_x,
                        3.0,
                        TAB_DIRTY_DOT_PX,
                        TAB_DIRTY_DOT_PX,
                    );
                    writer.end();
                }
                writer.end();
            }
            if overflow {
                let more_label = crate::workbench_app::i18n::tr("common-more-panels");
                icon_button_a11y(
                    writer,
                    zone_key(zone).child(100),
                    context.styles.shell.controls.icon_button,
                    KodeIcon::MoreHorizontal,
                    context.styles.text.inherit,
                    context.routes.toggle_overflow.bind(zone_raw(zone)),
                    (SemanticRole::Button, more_label.as_str()),
                );
            }
        },
    );
}

/// Computes the physical height available to one top or bottom stripe zone.
fn zone_height(viewport_height: f32, _zone: StripeZone) -> f32 {
    (viewport_height - TOP_BAR - STATUS_HEIGHT).max(0.0) / 2.0 - PANEL_GAP
}

/// Returns visible button count and whether an overflow trigger must be reserved.
pub(crate) fn visible_button_count(total: usize, available_height: f32) -> (usize, bool) {
    if total == 0 || !available_height.is_finite() {
        return (0, false);
    }
    let stride = STRIPE_BTN + PANEL_GAP;
    let capacity = ((available_height + PANEL_GAP) / stride).floor().max(0.0) as usize;
    if total <= capacity {
        return (total, false);
    }
    (capacity.saturating_sub(1), true)
}

/// Returns whether a stripe panel shows a subtle status dot (dirty commit / unread notices).
///
/// Commit shows a dot while the working tree has any pending change; Notifications shows a dot
/// only while there is at least one unread entry. Both stay dots so the icon is never obscured.
fn panel_has_status_dot(context: &RenderContext<'_>, panel: PanelId) -> bool {
    match panel {
        PanelId::Commit => context.has_commit_changes,
        PanelId::Notifications => context.shell.notifications.unread_count() > 0,
        _ => false,
    }
}

/// Returns the stable node key for one physical zone.
const fn zone_key(zone: StripeZone) -> kpui::prelude::NodeKey {
    key(match zone {
        StripeZone::LeftTop => "kode/stripe/left-top",
        StripeZone::LeftBottom => "kode/stripe/left-bottom",
        StripeZone::RightTop => "kode/stripe/right-top",
        StripeZone::RightBottom => "kode/stripe/right-bottom",
    })
}

/// Encodes a zone for the overflow route decoder.
pub(crate) const fn zone_raw(zone: StripeZone) -> u64 {
    match zone {
        StripeZone::LeftTop => 0,
        StripeZone::LeftBottom => 1,
        StripeZone::RightTop => 2,
        StripeZone::RightBottom => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_reserves_one_more_button_only_when_required() {
        assert_eq!(visible_button_count(3, 200.0), (3, false));
        // 100px / 30px stride = 3 slots; 20 panels force one overflow trigger (2 buttons + more).
        assert_eq!(visible_button_count(20, 100.0), (2, true));
        assert_eq!(visible_button_count(0, 100.0), (0, false));
    }

    #[test]
    fn right_stripe_contains_only_structure_and_notifications() {
        assert_eq!(
            zone_panels(StripeZone::RightTop),
            &[PanelId::Outline, PanelId::Notifications]
        );
        assert_eq!(zone_panels(StripeZone::RightBottom), &[]);
        assert_eq!(
            zone_panels(StripeZone::LeftTop),
            &[PanelId::Project, PanelId::Commit, PanelId::Search]
        );
        assert_eq!(
            zone_panels(StripeZone::LeftBottom),
            &[PanelId::Git, PanelId::Terminal, PanelId::Problems]
        );
    }

    /// U1 requirement: uniform 16px icon inside a 30px hit box on the 40px rail.
    #[test]
    fn stripe_button_and_icon_metrics_are_enlarged_inside_the_rail() {
        use crate::workbench_app::chrome::tokens::{STRIPE_BTN, STRIPE_ICON_PX, STRIPE_W};
        let (icon, button, rail) = (STRIPE_ICON_PX, STRIPE_BTN, STRIPE_W);
        assert_eq!(button, 30.0, "stripe button hit box must be 30px");
        assert_eq!(icon, 16.0, "stripe icon must use uniform 16px scale");
        assert_eq!(rail, 40.0, "stripe rail must be 40px");
        assert!(
            icon < button && button < rail,
            "icon < button < 40px rail must hold: {icon} < {button} < {rail}"
        );
    }

    /// B4 requirement: every stripe button follows the unified three-state IDEA click rule.
    #[test]
    fn every_stripe_button_cycles_through_all_three_focus_states() {
        use crate::workbench_app::shell_state::{ActiveInput, DockArea, ShellState};

        fn dock(sh: &ShellState, area: DockArea) -> crate::workbench_app::shell_state::DockState {
            sh.dock(area)
        }

        let panels = [
            StripeZone::LeftTop,
            StripeZone::LeftBottom,
            StripeZone::RightTop,
            StripeZone::RightBottom,
        ]
        .into_iter()
        .flat_map(|zone| zone_panels(zone).iter().copied())
        .collect::<Vec<_>>();
        assert!(!panels.is_empty());

        for panel in panels {
            let mut sh = ShellState::default();
            let area = sh.placement(panel).zone.dock_area();
            // Baseline: dock closed and unfocused.
            match area {
                DockArea::Left => sh.left.open = false,
                DockArea::Right => sh.right.open = false,
                DockArea::Bottom => sh.bottom.open = false,
            }
            sh.panel_focus = None;

            // 1) closed -> open + focus.
            sh.toggle_panel(panel);
            assert!(dock(&sh, area).open, "{panel:?}: closed click must open");
            assert_eq!(dock(&sh, area).active, panel);
            assert_eq!(sh.panel_focus, Some(panel), "{panel:?}: open must focus");

            // 2) focused -> close.
            sh.toggle_panel(panel);
            assert!(!dock(&sh, area).open, "{panel:?}: focused click must close");
            assert_eq!(sh.panel_focus, None);

            // 3) reopened + focus, then simulate losing focus (editor click keeps dock open).
            sh.toggle_panel(panel);
            assert!(dock(&sh, area).open);
            sh.active_input = ActiveInput::Editor;
            sh.w6.explorer_tree_focused = false;
            sh.w6.explorer_filter_focused = false;
            sh.panel_focus = None;
            sh.toggle_panel(panel);
            assert!(
                dock(&sh, area).open,
                "{panel:?}: open+unfocused click must focus, not close"
            );
            assert_eq!(sh.panel_focus, Some(panel));
        }
    }

    /// B4 requirement: Dark & Light active and inactive stripe icons keep clear high contrast.
    #[test]
    fn stripe_icon_ink_has_high_contrast_in_dark_and_light() {
        use crate::workbench_app::theme::{DARK, LIGHT, ThemeColors};

        fn contrast(fg: kpui::types::Color, bg: kpui::types::Color) -> f32 {
            fn luminance(color: kpui::types::Color) -> f32 {
                let [r, g, b, _] = color.to_rgba8_premul();
                let lin = |c: u8| {
                    let s = f32::from(c) / 255.0;
                    if s <= 0.04045 {
                        s / 12.92
                    } else {
                        ((s + 0.055) / 1.055).powf(2.4)
                    }
                };
                0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
            }
            let a = luminance(fg);
            let c = luminance(bg);
            (a.max(c) + 0.05) / (a.min(c) + 0.05)
        }

        fn check(name: &str, colors: &ThemeColors) {
            // Active icon inherits `stripe_active_fg` over the neutral active fill.
            let active = contrast(colors.stripe_active_fg, colors.stripe_active_bg);
            assert!(
                active >= 4.5,
                "{name}: active stripe icon contrast {active:.2} must be >= 4.5"
            );
            // Inactive icon inherits `text_muted` over the transparent rail (frame) surface.
            let inactive = contrast(colors.text_muted, colors.frame);
            assert!(
                inactive >= 4.5,
                "{name}: inactive stripe icon contrast {inactive:.2} must be >= 4.5"
            );
        }

        check("Kode Dark", &DARK);
        check("Kode Light", &LIGHT);
    }

    /// Regression: the stripe status dot must use parent-relative `LOCAL_OFFSET`, never `OVERLAY_OFFSET`.
    #[test]
    fn stripe_status_dot_uses_local_offset_not_overlay_offset() {
        use kpui::prelude::{HeadlessHost, LocalNodeKey, Px, Size, WindowId};

        let dir = std::env::temp_dir().join(format!(
            "kode-w6-stripe-dot-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
            assert!(out.status.success(), "git {args:?} failed");
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Kode"]);
        run(&["config", "user.email", "kode@local"]);
        std::fs::write(dir.join("seed.txt"), "seed\n").unwrap_or_else(|e| panic!("write: {e}"));
        run(&["add", "-A"]);
        run(&["commit", "-m", "seed"]);
        std::fs::write(dir.join("dirty.txt"), "dirty\n").unwrap_or_else(|e| panic!("write: {e}"));

        let mut session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        session.controller.borrow_mut().refresh_git_state();
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed: {e}"));
        let dot_key = crate::workbench_app::emit::common::panel_key(PanelId::Commit).child(2);
        let over = session
            .runtime
            .kernel()
            .committed_layout_override(session.scopes.root, LocalNodeKey::semantic(dot_key))
            .unwrap_or_else(|| panic!("expected Commit stripe status dot override"));
        assert!(over.has_local_offset(), "dot must use LOCAL_OFFSET");
        assert!(!over.is_overlay(), "dot must not use viewport-relative OVERLAY_OFFSET");
        assert_eq!(over.offset_x_px(), STRIPE_BTN - TAB_DIRTY_DOT_PX - 3.0);
        assert_eq!(over.offset_y_px(), 3.0);
        assert_eq!(over.width_px(), TAB_DIRTY_DOT_PX);
        assert_eq!(over.height_px(), TAB_DIRTY_DOT_PX);
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
