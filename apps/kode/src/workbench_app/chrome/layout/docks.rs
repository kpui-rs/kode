// @author kongweiguang

//! Side/bottom dock surfaces and content-row style registration.

mod extra;
#[cfg(test)]
pub(crate) use self::extra::{DARK_EXPLORER_SELECTED_BG, explorer_selected_row_bg};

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

/// Registers transparent tool tabs with a 3px accent underline for the active tab.
#[allow(
    dead_code,
    reason = "Shared registration hook for the parallel bottom-tool emitters"
)]
pub(crate) fn register_tool_tabs(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DockToolTabStyles, RegisterError> {
    register_tool_tabs_for_metrics(setup, colors, tokens::ui_scale_metrics(13))
}

/// Registers tool tabs scaled to `metrics` so `12..=16 px` labels never clip vertically.
fn register_tool_tabs_for_metrics(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<DockToolTabStyles, RegisterError> {
    Ok(DockToolTabStyles {
        tab: register_tool_tab(setup, colors, false, metrics)?,
        tab_active: register_tool_tab(setup, colors, true, metrics)?,
    })
}

/// Builds one flat, transparent tool tab with body text and an optional active underline.
fn register_tool_tab(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    active: bool,
    metrics: tokens::UiScaleMetrics,
) -> Result<StyleId, RegisterError> {
    let underline = if active {
        tokens::TAB_UNDERLINE
    } else {
        0.0
    };
    let border_color = if active {
        colors.accent
    } else {
        colors.divider
    };
    let tab_h = tokens::DOCK_TAB_HEIGHT.max(metrics.dropdown_trigger_height_px);
    let font_px = if metrics.ui_font_px == 13 {
        FONT_STATUS
    } else {
        Px(f32::from(metrics.ui_font_px))
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    Sizing::FitContent,
                    fixed(tab_h),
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
                    .with_font_size(font_px),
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

/// Registers dock surfaces and content styles at the default `13 px` UI font size.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<DockStyles, RegisterError> {
    register_for_ui_font(setup, colors, 13)
}

/// Registers dock surfaces, headers, tabs, and tree rows scaled to `ui_font_size` (`12..=16 px`).
pub(crate) fn register_for_ui_font(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    ui_font_size: u8,
) -> Result<DockStyles, RegisterError> {
    let metrics = tokens::ui_scale_metrics(ui_font_size);
    let (left, right, full, header, body) = register_surfaces(setup, colors, metrics)?;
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
        register_content(setup, colors, metrics)?;
    let (scrollbar_track, scrollbar_thumb) = register_scrollbar(setup, colors)?;
    // Flat transparent tool tabs (thin active underline) shared by the terminal session rail.
    let tool_tabs = register_tool_tabs_for_metrics(setup, colors, metrics)?;
    let (centered_body, banner_bar) = extra::register_extra_surfaces(setup, colors)?;
    let explorer_quads = extra::register_explorer_quad_styles(setup, colors, metrics)?;
    Ok(DockStyles {
        left,
        right,
        bottom,
        full,
        header,
        body,
        centered_body,
        banner_bar,
        input,
        commit_bar,
        commit_footer,
        tool_tab: tool_tabs.tab,
        tool_tab_active: tool_tabs.tab_active,
        tree_row,
        tree_row_selected,
        explorer_row_selected: explorer_quads.row_selected,
        explorer_row_current: explorer_quads.row_current,
        explorer_rename_input: explorer_quads.rename_input, explorer_rename_selection: explorer_quads.rename_selection,
        explorer_dirty_dot_slot: explorer_quads.dirty_dot_slot,
        explorer_dirty_dot: explorer_quads.dirty_dot,
        explorer_dirty_dot_white: explorer_quads.dirty_dot_white,
        scrollbar_track,
        scrollbar_thumb,
    })
}

/// Registers flat side/full dock surfaces and their single-tool headers.
fn register_surfaces(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<StyleTuple5, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let header_h = PANEL_HEADER_H.max(f32::from(metrics.ui_font_px) + 18.0);
    let header_font = if metrics.ui_font_px == 13 {
        fs.sm()
    } else {
        Px(f32::from(metrics.ui_font_px))
    };
    let body_font = if metrics.ui_font_px == 13 {
        fs.base()
    } else {
        Px(f32::from(metrics.ui_font_px))
    };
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
                fixed(header_h),
                Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s12()),
                AlignItems::Center,
            )
            .with_justify_content(JustifyContent::SpaceBetween)
            .with_gap(sp.s6())
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
            colors.dock,
            colors.text_body,
            header_font,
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
            body_font,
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

/// Registers input, Commit, and Explorer row styles scaled to `metrics`.
fn register_content(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<StyleTuple5, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let input_h = 26.0_f32.max(metrics.settings_search_height_px);
    let commit_bar_h = 30.0_f32.max(metrics.settings_button_height_px + 2.0);
    let font_sm = if metrics.ui_font_px == 13 { fs.sm() } else { Px(f32::from(metrics.ui_font_px)) };
    let status_font = if metrics.ui_font_px == 13 { FONT_STATUS } else { font_sm };
    let input_entry = StyleEntry::new()
        .with_layout(
            row(
                grow_min_zero(),
                fixed(input_h),
                Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
                AlignItems::Center,
            )
            .with_gap(sp.s4())
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
        )
        .with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(colors.input_bg))
                .with_foreground(ColorVal::literal(colors.text_body))
                .with_border_color(ColorVal::literal(colors.input_border))
                .with_border_widths(Edges::all(Px(1.0)))
                .with_corner_radii(Corners::all(rad.md()))
                .with_font_size(font_sm),
        )
        .with_variants(
            VariantSet::new()
                .with_rule(StateMask::HOVER, PaintOverride::new().with_border_color(ColorVal::literal(colors.border_hover)))
                .with_rule(StateMask::FOCUS_VISIBLE, PaintOverride::new().with_border_color(ColorVal::literal(colors.accent))),
        )
        .with_cursor(CursorIcon::Text)
        .with_transition(TransitionSpec::fast());
    let commit_bar = container(
        setup,
        row(grow(), fixed(commit_bar_h), Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s8()), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween),
        colors.dock,
        colors.text_muted,
        status_font,
    )?;
    let commit_footer = container(
        setup,
        column(
            grow_min_zero(),
            Sizing::FitContent,
            padding(sp.s8().0),
            AlignItems::Stretch,
        )
        .with_gap(ICON_LABEL_GAP)
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        colors.dock,
        colors.text_body,
        font_sm,
    )?;
    Ok((
        intern(setup, input_entry)?,
        commit_bar,
        commit_footer,
        tree_row(setup, colors, false, metrics)?,
        tree_row(setup, colors, true, metrics)?,
    ))
}

/// Builds one scaled tree row with smooth hover/press transitions and pointer cursor.
fn tree_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
    metrics: tokens::UiScaleMetrics,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let row_h = TREE_ROW.max(metrics.tree_row_height_px);
    let font_px = if metrics.ui_font_px == 13 {
        fs.base()
    } else {
        Px(f32::from(metrics.ui_font_px))
    };
    // Explorer rows: rounded inset selection pill, subtle hover, primary body ink.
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
                    fixed(row_h),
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
                    .with_font_size(font_px),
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
