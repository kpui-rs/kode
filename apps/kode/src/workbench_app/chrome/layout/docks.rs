// @author kongweiguang

//! Side/bottom dock surfaces and content-row style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintOverride, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, StateMask};

use super::super::tokens::{self, CONTROL_GAP, FONT_MICRO, FONT_STATUS, ICON_LABEL_GAP, TIGHT_GAP};
use super::super::{
    column, container, fixed, grow, grow_min_zero, intern, no_padding, padding, row,
};
use super::DockStyles;
use crate::workbench_app::geometry::{PANEL_HEADER_H, TREE_ROW};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

type StyleTuple5 = (StyleId, StyleId, StyleId, StyleId, StyleId);

/// Styles for the flat tool tabs shared by bottom panels and their local tab strips.
#[allow(dead_code, reason = "Consumed by the parallel bottom-tool emitters")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct DockToolTabStyles {
    pub(crate) tab: StyleId,
    pub(crate) tab_active: StyleId,
}

/// Registers transparent 28px tool tabs with a 3px accent underline for the active tab.
#[allow(
    dead_code,
    reason = "Shared registration hook for the parallel bottom-tool emitters"
)]
pub(crate) fn register_tool_tabs(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DockToolTabStyles, RegisterError> {
    Ok(DockToolTabStyles {
        tab: register_tool_tab(setup, colors, false)?,
        tab_active: register_tool_tab(setup, colors, true)?,
    })
}

/// Builds one flat, transparent tool tab with body text and an optional active underline.
fn register_tool_tab(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let underline = if active {
        tokens::DOCK_TAB_UNDERLINE
    } else {
        0.0
    };
    let border_color = if active {
        colors.accent
    } else {
        colors.divider
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(tokens::DOCK_TAB_HEIGHT),
                    Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
                    AlignItems::Center,
                )
                .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::literal(if active {
                        colors.text_body
                    } else {
                        colors.text_muted
                    }))
                    .with_border_color(ColorVal::literal(border_color))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(underline), Px(0.0)))
                    .with_font_size(FONT_STATUS),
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
                            .with_background(ColorVal::literal(colors.active_surface))
                            .with_foreground(ColorVal::literal(colors.text_body)),
                    ),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )
}

/// Registers dock surfaces and content styles in bounded helpers.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DockStyles, RegisterError> {
    let (left, right, full, header, body) = register_surfaces(setup, colors)?;
    // Bottom dock content (terminal) shares the recessed editor card surface; its header
    // and session bars stay on the chrome surface so only the body reads as terminal paper.
    let bottom = flat_surface(
        setup,
        column(
            grow_min_zero(),
            grow_min_zero(),
            no_padding(),
            AlignItems::Stretch,
        )
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        colors,
        colors.card,
        Edges::new(tokens::DIVIDER_PX, Px(0.0), Px(0.0), Px(0.0)),
    )?;
    let (input, commit_bar, commit_footer, tree_row, tree_row_selected) =
        register_content(setup, colors)?;
    let (scrollbar_track, scrollbar_thumb) = register_scrollbar(setup, colors)?;
    // Flat transparent tool tabs (thin active underline) shared by the terminal session rail.
    let tool_tabs = register_tool_tabs(setup, colors)?;
    Ok(DockStyles {
        left,
        right,
        bottom,
        full,
        header,
        body,
        input,
        commit_bar,
        commit_footer,
        tool_tab: tool_tabs.tab,
        tool_tab_active: tool_tabs.tab_active,
        tree_row,
        tree_row_selected,
        scrollbar_track,
        scrollbar_thumb,
    })
}

/// Registers flat side/full dock surfaces and their single-tool headers.
fn register_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    Ok((
        flat_surface(
            setup,
            column(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors,
            colors.dock,
            Edges::new(Px(0.0), tokens::DIVIDER_PX, Px(0.0), Px(0.0)),
        )?,
        flat_surface(
            setup,
            column(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            ),
            colors,
            colors.dock,
            Edges::new(Px(0.0), Px(0.0), Px(0.0), tokens::DIVIDER_PX),
        )?,
        flat_surface(
            setup,
            column(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            )
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors,
            colors.dock,
            Edges::all(Px(0.0)),
        )?,
        container(
            setup,
            row(
                grow_min_zero(),
                fixed(PANEL_HEADER_H),
                Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s12()),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween)
            .with_gap(sp.s6())
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.dock,
            colors.text_body,
            fs.sm(),
        )?,
        // Transparent body lets each dock surface own its background (chrome side docks,
        // recessed terminal card) without duplicating fills or seams.
        container(
            setup,
            column(
                grow_min_zero(),
                grow_min_zero(),
                no_padding(),
                AlignItems::Stretch,
            )
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
            Color::TRANSPARENT,
            colors.text_body,
            fs.base(),
        )?,
    ))
}

/// Registers one full-bleed dock surface with a single-pixel divider edge.
fn flat_surface(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    colors: ThemeColors,
    background: Color,
    border_widths: Edges<Px>,
) -> Result<StyleId, RegisterError> {
    let fs = tokens::font_scale();
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(background))
                .with_foreground(ColorVal::literal(colors.text_body))
                .with_font_size(fs.base())
                .with_border_color(ColorVal::literal(colors.divider))
                .with_border_widths(border_widths),
        ),
    )
}

/// Registers input, Commit, and exact 22px Explorer row styles.
fn register_content(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleTuple5, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    Ok((
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        grow(),
                        fixed(26.0),
                        Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
                        AlignItems::Center,
                    )
                    .with_gap(sp.s4()),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.input_bg))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.input_border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(rad.md()))
                        .with_font_size(fs.sm()),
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
                Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s8()),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween),
            colors.dock,
            colors.text_muted,
            FONT_STATUS,
        )?,
        container(
            setup,
            column(
                grow(),
                Sizing::FitContent,
                padding(sp.s8().0),
                AlignItems::Stretch,
            )
            .with_gap(ICON_LABEL_GAP),
            colors.dock,
            colors.text_body,
            fs.sm(),
        )?,
        tree_row(setup, colors, false)?,
        tree_row(setup, colors, true)?,
    ))
}

/// Builds one 22px tree row with smooth hover/press transitions and pointer cursor.
fn tree_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    // IDEA explorer rows: neutral rectangular selection, weaker hover, primary body ink.
    let base_bg = if selected {
        colors.active_row
    } else {
        Color::TRANSPARENT
    };
    let hover_bg = if selected {
        colors.active_row
    } else {
        colors.list_hover
    };
    let active_bg = if selected {
        colors.active_row
    } else {
        colors.list_selected_unfocused
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(TREE_ROW),
                    Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()),
                    AlignItems::Center,
                )
                .with_gap(CONTROL_GAP),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(base_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_corner_radii(Corners::all(Px(tokens::RADIUS_LIST_ROW)))
                    .with_font_size(fs.base()),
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
    let thumb_color = kpui::kit::with_alpha(colors.text_dim, 110.0 / 255.0);
    let thumb_hover = kpui::kit::with_alpha(colors.text_dim, 175.0 / 255.0);
    let thumb_active = kpui::kit::with_alpha(colors.text_dim, 220.0 / 255.0);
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
        FONT_MICRO,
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
                    .with_corner_radii(Corners::all(TIGHT_GAP)),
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
