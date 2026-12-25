// @author kongweiguang

//! Editor tab rail, animated hover/active tabs, and close button style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

pub(super) type TabStyleTuple = (
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
    StyleId,
);
type StyleTuple4 = (StyleId, StyleId, StyleId, StyleId);
type StyleTuple5 = (StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers the 34px tab bar, intrinsic-width tabs, and explicit 10px/8px + 8px close spacing.
pub(super) fn register_tabs(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<TabStyleTuple, RegisterError> {
    let (tabbar, tabs_scroll, tab, tab_active) = register_tab_shell(setup, colors)?;
    let (tab_accent, tab_accent_idle, tab_content, tab_close, tab_actions) =
        register_tab_items(setup, colors)?;
    Ok((
        tabbar,
        tabs_scroll,
        tab,
        tab_active,
        tab_accent,
        tab_accent_idle,
        tab_content,
        tab_close,
        tab_actions,
    ))
}

/// Registers the 34px tab bar rail and intrinsic-width tab wrappers.
fn register_tab_shell(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple4, RegisterError> {
    Ok((
        container(
            setup,
            row(
                grow(),
                fixed(34.0),
                Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(0.0)),
                AlignItems::Stretch,
            ),
            colors.dock,
            colors.text_body,
            Px(12.0),
        )?,
        container(
            setup,
            row(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors.dock,
            colors.text_body,
            Px(12.0),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(column(
                    Sizing::FitContent,
                    grow(),
                    no_padding(),
                    AlignItems::Stretch,
                ))
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_muted))
                        .with_font_size(Px(12.0)),
                )
                .with_variants(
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
                                .with_background(ColorVal::literal(colors.active_row))
                                .with_foreground(ColorVal::literal(colors.text_body)),
                        ),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(column(
                    Sizing::FitContent,
                    grow(),
                    no_padding(),
                    AlignItems::Stretch,
                ))
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.card))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_font_size(Px(12.0)),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?,
    ))
}

/// Registers tab accents, foreground-inheriting content row, close button, and trailing actions.
fn register_tab_items(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    Ok((
        container(
            setup,
            column(grow(), fixed(2.0), no_padding(), AlignItems::Stretch),
            colors.accent,
            colors.accent,
            Px(12.0),
        )?,
        container(
            setup,
            column(grow(), fixed(2.0), no_padding(), AlignItems::Stretch),
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            Px(12.0),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        Sizing::FitContent,
                        fixed(32.0),
                        Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(10.0)),
                        AlignItems::Center,
                    )
                    .with_gap(Px(6.0)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::INHERIT)
                        .with_font_size(Px(12.0)),
                ),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(fixed(18.0), fixed(18.0), no_padding(), AlignItems::Center)
                        .with_justify_content(JustifyContent::Center),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_dim))
                        .with_corner_radii(Corners::all(Px(4.0)))
                        .with_font_size(Px(12.0)),
                )
                .with_variants(
                    VariantSet::new()
                        .with_rule(
                            StateMask::HOVER,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(colors.active_row))
                                .with_foreground(ColorVal::literal(colors.text_body)),
                        )
                        .with_rule(
                            StateMask::ACTIVE,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(colors.active_surface))
                                .with_foreground(ColorVal::literal(colors.text_body)),
                        ),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::micro()),
        )?,
        container(
            setup,
            row(
                Sizing::FitContent,
                grow(),
                Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(4.0)),
                AlignItems::Center,
            )
            .with_gap(Px(2.0)),
            Color::TRANSPARENT,
            colors.text_muted,
            Px(12.0),
        )?,
    ))
}
