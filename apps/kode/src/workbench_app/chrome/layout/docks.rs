// @author kongweiguang

//! Side/bottom dock surfaces and content-row style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use super::super::{
    card, column, container, fixed, grow, grow_min_zero, intern, no_padding, padding, row,
};
use super::DockStyles;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::SPLIT_HEIGHT_TIERS;
use crate::workbench_app::theme::ThemeColors;

type StyleTuple5 = (StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers dock surfaces and content styles in bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DockStyles, RegisterError> {
    let (left, right, full, header, body) = register_surfaces(setup, colors)?;
    let bottom_tiers = [
        bottom_tier_style(setup, colors, SPLIT_HEIGHT_TIERS[0])?,
        bottom_tier_style(setup, colors, SPLIT_HEIGHT_TIERS[1])?,
        bottom_tier_style(setup, colors, SPLIT_HEIGHT_TIERS[2])?,
        bottom_tier_style(setup, colors, SPLIT_HEIGHT_TIERS[3])?,
    ];
    let (input, commit_bar, commit_footer, tree_row, tree_row_selected) =
        register_content(setup, colors)?;
    let (scrollbar_track, scrollbar_thumb) = register_scrollbar(setup, colors)?;
    Ok(DockStyles {
        left,
        right,
        bottom_tiers,
        full,
        header,
        body,
        input,
        commit_bar,
        commit_footer,
        tree_row,
        tree_row_selected,
        scrollbar_track,
        scrollbar_thumb,
    })
}

/// Registers one quantized split-drawer height tier matching the shared threshold calculator.
fn bottom_tier_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    height: f32,
) -> Result<StyleId, RegisterError> {
    card(
        setup,
        column(grow(), fixed(height), no_padding(), AlignItems::Stretch),
        colors.dock,
        colors.text_body,
        Px(13.0),
        colors.divider,
        Px(10.0),
    )
}

/// Registers side/full dock surfaces and their 32px headers.
fn register_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    Ok((
        card(
            setup,
            column(
                fixed(264.0),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.dock,
            colors.text_body,
            Px(13.0),
            colors.divider,
            Px(10.0),
        )?,
        card(
            setup,
            column(
                fixed(280.0),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.dock,
            colors.text_body,
            Px(13.0),
            colors.divider,
            Px(10.0),
        )?,
        card(
            setup,
            column(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.dock,
            colors.text_body,
            Px(13.0),
            colors.divider,
            Px(10.0),
        )?,
        container(
            setup,
            row(
                grow(),
                fixed(32.0),
                Edges::new(Px(0.0), Px(8.0), Px(0.0), Px(12.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween)
            .with_gap(Px(6.0)),
            colors.dock,
            colors.text_body,
            Px(12.0),
        )?,
        container(
            setup,
            column(grow(), grow_min_zero(), no_padding(), AlignItems::Stretch),
            colors.dock,
            colors.text_body,
            Px(13.0),
        )?,
    ))
}

/// Registers input, Commit, and exact 24px Explorer row styles.
fn register_content(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    Ok((
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        grow(),
                        fixed(26.0),
                        Edges::new(Px(0.0), Px(8.0), Px(0.0), Px(8.0)),
                        AlignItems::Center,
                    )
                    .with_gap(Px(4.0)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.input_bg))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.input_border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(Px(6.0)))
                        .with_font_size(Px(12.0)),
                )
                .with_variants(
                    VariantSet::new()
                        .with_rule(
                            StateMask::HOVER,
                            PaintOverride::new()
                                .with_border_color(ColorVal::literal(colors.border_hover)),
                        )
                        .with_rule(
                            StateMask::FOCUS_VISIBLE,
                            PaintOverride::new()
                                .with_border_color(ColorVal::literal(colors.accent)),
                        ),
                )
                .with_cursor(CursorIcon::Text)
                .with_transition(TransitionSpec::fast()),
        )?,
        container(
            setup,
            row(
                grow(),
                fixed(30.0),
                Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(8.0)),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween),
            colors.dock,
            colors.text_muted,
            Px(11.5),
        )?,
        container(
            setup,
            column(
                grow(),
                Sizing::FitContent,
                padding(8.0),
                AlignItems::Stretch,
            )
            .with_gap(Px(7.0)),
            colors.dock,
            colors.text_body,
            Px(12.0),
        )?,
        tree_row(setup, colors, false)?,
        tree_row(setup, colors, true)?,
    ))
}

/// Builds one 24px tree row with smooth hover/press transitions and pointer cursor.
fn tree_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
) -> Result<StyleId, RegisterError> {
    let base_bg = if selected {
        colors.active_row
    } else {
        Color::TRANSPARENT
    };
    let hover_bg = if selected {
        colors.active_row
    } else {
        colors.hover_row
    };
    let active_bg = if selected {
        colors.accent_soft
    } else {
        colors.active_row
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(24.0),
                    Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(6.0)),
                    AlignItems::Center,
                )
                .with_gap(Px(5.0)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(base_bg))
                    .with_foreground(ColorVal::literal(if selected {
                        colors.text_body
                    } else {
                        colors.text_muted
                    }))
                    .with_corner_radii(Corners::all(Px(6.0)))
                    .with_font_size(Px(12.5)),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(hover_bg))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new()
                            .with_background(ColorVal::literal(active_bg))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )
}

/// Registers slim vertical scrollbar track and thumb styles shared across virtualized panes.
fn register_scrollbar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let [r, g, b, _] = colors.text_dim.to_rgba8_premul();
    let thumb_color = crate::workbench_app::theme::rgba(r, g, b, 110);
    let thumb_hover = crate::workbench_app::theme::rgba(r, g, b, 175);
    let thumb_active = crate::workbench_app::theme::rgba(r, g, b, 220);
    let track = container(
        setup,
        column(
            fixed(6.0),
            grow_min_zero(),
            no_padding(),
            AlignItems::Center,
        ),
        Color::TRANSPARENT,
        Color::TRANSPARENT,
        Px(10.0),
    )?;
    let thumb = intern(
        setup,
        StyleEntry::new()
            .with_layout(column(
                fixed(4.0),
                fixed(24.0),
                no_padding(),
                AlignItems::Stretch,
            ))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(thumb_color))
                    .with_corner_radii(Corners::all(Px(2.0))),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(
                        StateMask::HOVER,
                        PaintOverride::new().with_background(ColorVal::literal(thumb_hover)),
                    )
                    .with_rule(
                        StateMask::ACTIVE,
                        PaintOverride::new().with_background(ColorVal::literal(thumb_active)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )?;
    Ok((track, thumb))
}
