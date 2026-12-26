// @author kongweiguang

//! Frame, topbar, stripe, and statusbar style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintOverride, PaintStyle, Px,
    Sizing, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, StateMask, WindowControlArea};

use super::super::tokens::{self, FONT_STATUS, FONT_TITLE, CONTROL_GAP, PANEL_INSET};
use super::super::{
    column, container, fixed, grow, grow_min_zero, intern, no_padding, padding, row,
};
use super::FrameStyles;
use crate::workbench_app::geometry::{
    PANEL_GAP, RADIUS_ROW, STATUS_HEIGHT, STRIPE_BTN, STRIPE_W, TOP_BAR,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

type StyleTuple7 = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);
type StyleTuple6 = (StyleId, StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers core frame and stripe styles in two bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<FrameStyles, RegisterError> {
    let (root_stack, root, workbench, topbar, topbar_group, fit_row, body) =
        register_core(setup, colors)?;
    let (stripe, stripe_zone, stripe_button, stripe_button_active, statusbar, spacer) =
        register_stripes(setup, colors)?;
    let topbar_pill = register_topbar_pill(setup, colors)?;
    let topbar_drag_space = intern(
        setup,
        StyleEntry::new().with_layout(
            LayoutStyle::new()
                .with_width(grow_min_zero())
                .with_height(fixed(TOP_BAR))
                .with_window_control_area(WindowControlArea::Drag),
        ),
    )?;
    Ok(FrameStyles {
        root_stack,
        root,
        workbench,
        topbar,
        topbar_drag_space,
        topbar_group,
        topbar_pill,
        fit_row,
        body,
        stripe,
        stripe_zone,
        stripe_button,
        stripe_button_active,
        statusbar,
        spacer,
    })
}

/// Registers the interactive topbar project/branch pill with smooth hover and press feedback.
fn register_topbar_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let variants = VariantSet::new()
        .with_rule(
            StateMask::HOVER,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.hover_row))
                .with_foreground(ColorVal::literal(colors.text_body)),
        )
        .with_rule(
            StateMask::ACTIVE,
            PaintOverride::new()
                .with_background(ColorVal::literal(colors.active_surface))
                .with_foreground(ColorVal::literal(colors.text_body)),
        );
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(26.0),
                    Edges::new(Px(0.0), sp.s6(), Px(0.0), CONTROL_GAP),
                    AlignItems::Center,
                )
                .with_gap(CONTROL_GAP),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(rad.md()))
                    .with_font_size(FONT_TITLE),
            )
            .with_variants(variants)
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

/// Registers the 34px frameless topbar with its 1px bottom divider hairline.
fn register_topbar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(grow_min_zero(), fixed(TOP_BAR), Edges::new(Px(0.0), sp.s6(), Px(0.0), Px(0.0)), AlignItems::Center)
                    .with_gap(sp.s6()),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.frame))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_border_color(ColorVal::literal(colors.divider))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)))
                    .with_font_size(fs.base()),
            ),
    )
}

/// Registers the outer stack, flex shell, workbench column, topbar, and body.
fn register_core(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple7, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    Ok((
        container(
            setup,
            LayoutStyle::new()
                .with_display(DisplayMode::Stack)
                .with_width(grow_min_zero())
                .with_height(grow_min_zero())
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.frame,
            colors.text_body,
            fs.base(),
        )?,
        container(
            setup,
            column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch)
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.frame,
            colors.text_body,
            fs.base(),
        )?,
        container(
            setup,
            column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.frame,
            colors.text_body,
            fs.base(),
        )?,
        register_topbar(setup, colors)?,
        container(
            setup,
            row(
                Sizing::FitContent,
                grow_min_zero(),
                no_padding(),
                AlignItems::Center,
            )
            .with_gap(sp.s4()),
            Color::TRANSPARENT,
            colors.text_body,
            fs.base(),
        )?,
        container(
            setup,
            row(
                Sizing::FitContent,
                Sizing::FitContent,
                no_padding(),
                AlignItems::Center,
            )
            .with_gap(sp.s4()),
            Color::TRANSPARENT,
            colors.text_body,
            fs.base(),
        )?,
        container(
            setup,
            row(
                grow_min_zero(),
                grow_min_zero(),
                Edges::new(Px(PANEL_GAP), Px(0.0), Px(PANEL_GAP), Px(0.0)),
                AlignItems::Stretch,
            ),
            colors.frame,
            colors.text_body,
            fs.base(),
        )?,
    ))
}

/// Registers both 32px stripes, 24px hit targets, and the 26px statusbar.
fn register_stripes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple6, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    Ok((
        container(
            setup,
            column(
                fixed(STRIPE_W),
                grow(),
                Edges::new(Px(PANEL_GAP), Px(0.0), Px(PANEL_GAP), Px(0.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween),
            colors.frame,
            colors.text_muted,
            fs.base(),
        )?,
        container(
            setup,
            column(
                grow(),
                Sizing::FitContent,
                padding(PANEL_GAP * 0.5),
                AlignItems::Center,
            )
            .with_gap(Px(PANEL_GAP)),
            Color::TRANSPARENT,
            colors.text_muted,
            fs.base(),
        )?,
        stripe_button_style(setup, colors, false)?,
        stripe_button_style(setup, colors, true)?,
        container(
            setup,
            row(
                grow(),
                fixed(STATUS_HEIGHT),
                Edges::new(Px(0.0), PANEL_INSET, Px(0.0), PANEL_INSET),
                AlignItems::Center,
            )
            .with_gap(sp.s6()),
            colors.frame,
            colors.text_muted,
            FONT_STATUS,
        )?,
        intern(
            setup,
            StyleEntry::new().with_layout(LayoutStyle::new().with_width(grow_min_zero())),
        )?,
    ))
}

/// Registers an idle or active 24px stripe icon button with smooth hover and press transitions.
fn stripe_button_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let fs = tokens::font_scale();
    let paint = if active {
        PaintStyle::new()
            .with_background(ColorVal::literal(colors.stripe_active_bg))
            .with_foreground(ColorVal::literal(colors.stripe_active_fg))
            .with_border_color(ColorVal::literal(Color::TRANSPARENT))
            .with_border_widths(Edges::all(Px(0.0)))
            .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
            .with_font_size(fs.base())
    } else {
        PaintStyle::new()
            .with_background(ColorVal::literal(Color::TRANSPARENT))
            .with_foreground(ColorVal::literal(colors.text_muted))
            .with_border_color(ColorVal::literal(Color::TRANSPARENT))
            .with_border_widths(Edges::all(Px(0.0)))
            .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
            .with_font_size(fs.base())
    };
    let variants = if active {
        VariantSet::new()
            .with_rule(
                StateMask::HOVER,
                PaintOverride::new().with_background(ColorVal::literal(colors.stripe_active_hover)),
            )
            .with_rule(
                StateMask::ACTIVE,
                PaintOverride::new().with_background(ColorVal::literal(colors.active_row)),
            )
            .with_rule(
                StateMask::FOCUS_VISIBLE,
                PaintOverride::new()
                    .with_border_color(ColorVal::literal(colors.accent))
                    .with_border_widths(Edges::all(Px(1.0))),
            )
    } else {
        VariantSet::new()
            .with_rule(
                StateMask::HOVER,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.hover_row))
                    .with_foreground(ColorVal::literal(colors.text_body)),
            )
            .with_rule(
                StateMask::ACTIVE,
                PaintOverride::new()
                    .with_background(ColorVal::literal(colors.active_surface))
                    .with_foreground(ColorVal::literal(colors.text_body)),
            )
            .with_rule(
                StateMask::FOCUS_VISIBLE,
                PaintOverride::new()
                    .with_border_color(ColorVal::literal(colors.accent))
                    .with_border_widths(Edges::all(Px(1.0))),
            )
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    fixed(STRIPE_BTN),
                    fixed(STRIPE_BTN),
                    no_padding(),
                    AlignItems::Center,
                )
                .with_justify_content(JustifyContent::Center),
            )
            .with_paint(paint)
            .with_variants(variants)
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kpui::prelude::{HeadlessHost, Size, WindowId};

    #[test]
    fn frame_renders_crisp_panel_borders_top_hairline_and_active_stripe() {
        let dir = std::env::temp_dir().join(format!("kode-p4-frame-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::new(),
            HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("fixture build failed: {e}"));
        let colors = crate::workbench_app::theme::DARK;
        let quads = session.runtime.frame_plan().quads();
        let has_topbar_hairline = quads.iter().any(|q| {
            q.bounds[1].abs() <= 1.0
                && q.bounds[2] >= 1200.0
                && (q.bounds[3] - TOP_BAR).abs() <= 1.0
                && q.border_widths_q2[2] >= 4
                && q.border_color == colors.divider.0
        });
        assert!(has_topbar_hairline, "expected 1px bottom hairline on topbar");
        let panel_border_count = quads
            .iter()
            .filter(|q| {
                q.bounds[1] >= TOP_BAR + PANEL_GAP - 1.0
                    && q.bounds[2] >= 200.0
                    && q.bounds[3] >= 200.0
                    && q.border_widths_q2[0] >= 4
                    && q.border_color == colors.popup_border.0
            })
            .count();
        assert!(
            panel_border_count >= 2,
            "expected crisp 1px popup_border on dock and editor panels, got {panel_border_count}"
        );
        let has_active_stripe = quads.iter().any(|q| {
            (q.bounds[2] - STRIPE_BTN).abs() <= 1.0
                && (q.bounds[3] - STRIPE_BTN).abs() <= 1.0
                && q.bg_color_a == colors.stripe_active_bg.0
        });
        assert!(has_active_stripe, "active stripe must use its neutral active surface");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
