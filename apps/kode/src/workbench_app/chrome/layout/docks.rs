// @author kongweiguang

//! Side/bottom dock surfaces, tool tabs, tree rows, scrollbar, and Explorer pill style registration.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners, StateMask};

use super::super::tokens::{self, CONTROL_GAP, FONT_MICRO, ICON_LABEL_GAP, TIGHT_GAP};
use super::super::{
    column, container, fixed, grow, grow_min_zero, intern, no_padding, padding, row,
};
use super::DockStyles;
use super::spec::{
    bordered, bottom_line, clip_all, hover_active, interactive, is_dark, left_line, ov_bg,
    ov_bg_fg, pad_lr, paint_box, paint_card, right_line, top_line, ui_font,
};
use crate::workbench_app::geometry::{PANEL_HEADER_H, TREE_ROW};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, UiTheme};

/// Crisp focused blue selection fill for Explorer rows in Dark mode (`9.9:1` vs white ink).
pub(crate) const DARK_EXPLORER_SELECTED_BG: Color =
    Color::from_rgba8_unpremultiplied(0x2E, 0x43, 0x6E, 0xFF);
/// Diameter of the centered filled directory Git dirty dot (logical pixels).
const EXPLORER_GIT_DOT_PX: f32 = 6.0;
/// Slot width housing the centered directory Git dirty dot (logical pixels).
const EXPLORER_GIT_DOT_SLOT_PX: f32 = 12.0;

/// Returns the crisp blue active selection background for an Explorer row in either theme.
pub(crate) const fn explorer_selected_row_bg(theme: UiTheme, colors: ThemeColors) -> Color {
    match theme {
        UiTheme::Dark => DARK_EXPLORER_SELECTED_BG,
        UiTheme::Light => colors.selection_bg,
    }
}

/// Styles for the flat tool tabs shared by bottom panels and their local tab strips.
#[allow(dead_code, reason = "Consumed by the parallel bottom-tool emitters")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct DockToolTabStyles {
    pub(crate) tab: StyleId,
    pub(crate) tab_active: StyleId,
}

/// Registers transparent tool tabs with a thin accent underline for the active tab.
#[allow(dead_code, reason = "Shared registration hook for the parallel bottom-tool emitters")]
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
    let (underline, border_color, fg) = if active {
        (tokens::TAB_UNDERLINE, colors.accent, colors.text_body)
    } else {
        (0.0, colors.divider, colors.text_muted)
    };
    let tab_h = tokens::DOCK_TAB_HEIGHT.max(metrics.dropdown_trigger_height_px);
    let layout = row(Sizing::FitContent, fixed(tab_h), pad_lr(10.0, 10.0), AlignItems::Center)
        .with_overflow(clip_all());
    let paint = paint_box(Color::TRANSPARENT, fg, ui_font(metrics))
        .with_border_color(ColorVal::literal(border_color))
        .with_border_widths(bottom_line(underline));
    let variants = hover_active(
        ov_bg_fg(colors.hover_row, colors.text_body),
        Some(ov_bg_fg(colors.active_surface, colors.text_body)),
    );
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::micro()))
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
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let div_px = tokens::DIVIDER_PX.0;
    let col_grow = column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch);
    let left = flat_surface(setup, col_grow, colors, colors.dock, right_line(div_px))?;
    let right = flat_surface(setup, col_grow, colors, colors.dock, left_line(div_px))?;
    // Bottom dock content shares the recessed editor card surface; chrome stays on dock.
    let bottom = flat_surface(setup, col_grow.with_overflow(clip_all()), colors, colors.card, top_line(div_px))?;
    let full = flat_surface(setup, col_grow.with_overflow(clip_all()), colors, colors.dock, Edges::all(Px(0.0)))?;
    let header_h = PANEL_HEADER_H.max(f32::from(metrics.ui_font_px) + 18.0);
    let body_font = if metrics.ui_font_px == 13 { fs.base() } else { Px(f32::from(metrics.ui_font_px)) };
    let header = container(
        setup,
        row(grow_min_zero(), fixed(header_h), pad_lr(sp.s12().0, sp.s8().0), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween)
            .with_gap(sp.s6())
            .with_overflow(clip_all()),
        colors.dock,
        colors.text_body,
        ui_font(metrics),
    )?;
    let body = container(setup, col_grow.with_overflow(clip_all()), Color::TRANSPARENT, colors.text_body, body_font)?;
    let (input, commit_bar, commit_footer, tree_row, tree_row_selected) =
        register_content(setup, colors, metrics)?;
    let (scrollbar_track, scrollbar_thumb) = register_scrollbar(setup, colors)?;
    let tool_tabs = register_tool_tabs_for_metrics(setup, colors, metrics)?;
    let centered_body = container(
        setup,
        column(grow(), grow_min_zero(), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::Center)
            .with_overflow(clip_all()),
        Color::TRANSPARENT,
        colors.text_body,
        fs.base(),
    )?;
    let banner_bar = bordered(
        setup,
        row(grow(), fixed(34.0), pad_lr(10.0, 10.0), AlignItems::Center).with_gap(Px(6.0)),
        colors.card_elevated,
        colors.text_body,
        colors.divider,
        bottom_line(1.0),
        Px(0.0),
        fs.sm(),
    )?;
    let eq = register_explorer_quads(setup, colors, metrics, body_font)?;
    Ok(DockStyles {
        left, right, bottom, full, header, body, centered_body, banner_bar,
        input, commit_bar, commit_footer,
        tool_tab: tool_tabs.tab,
        tool_tab_active: tool_tabs.tab_active,
        tree_row, tree_row_selected,
        explorer_row_selected: eq.0,
        explorer_row_current: eq.1,
        explorer_rename_input: eq.2,
        explorer_rename_selection: eq.3,
        explorer_dirty_dot_slot: eq.4,
        explorer_dirty_dot: eq.5,
        explorer_dirty_dot_white: eq.6,
        scrollbar_track, scrollbar_thumb,
    })
}

/// Registers one full-bleed dock surface with a single-pixel divider edge.
fn flat_surface(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    colors: ThemeColors,
    background: Color,
    border_widths: Edges<Px>,
) -> Result<StyleId, RegisterError> {
    bordered(setup, layout, background, colors.text_body, colors.divider, border_widths, Px(0.0), tokens::font_scale().base())
}

/// Registers input, Commit, and Explorer row styles scaled to `metrics`.
fn register_content(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let font_sm = ui_font(metrics);
    let input_h = 26.0_f32.max(metrics.settings_search_height_px);
    let commit_bar_h = 30.0_f32.max(metrics.settings_button_height_px + 2.0);
    let input = interactive(
        setup,
        row(grow_min_zero(), fixed(input_h), pad_lr(sp.s8().0, sp.s8().0), AlignItems::Center)
            .with_gap(sp.s4())
            .with_overflow(clip_all()),
        paint_card(colors.input_bg, colors.text_body, colors.input_border, Edges::all(Px(1.0)), tokens::radii().md(), font_sm),
        VariantSet::new()
            .with_rule(StateMask::HOVER, kpui::prelude::PaintOverride::new().with_border_color(ColorVal::literal(colors.border_hover)))
            .with_rule(StateMask::FOCUS_VISIBLE, kpui::prelude::PaintOverride::new().with_border_color(ColorVal::literal(colors.accent))),
        CursorIcon::Text,
        Some(TransitionSpec::fast()),
    )?;
    let commit_bar = container(
        setup,
        row(grow(), fixed(commit_bar_h), pad_lr(sp.s8().0, sp.s6().0), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween),
        colors.dock,
        colors.text_muted,
        font_sm,
    )?;
    let commit_footer = container(
        setup,
        column(grow_min_zero(), Sizing::FitContent, padding(sp.s8().0), AlignItems::Stretch)
            .with_gap(ICON_LABEL_GAP)
            .with_overflow(clip_all()),
        colors.dock,
        colors.text_body,
        font_sm,
    )?;
    Ok((input, commit_bar, commit_footer, tree_row(setup, colors, false, metrics)?, tree_row(setup, colors, true, metrics)?))
}

/// Builds one scaled tree row with smooth hover/press transitions and pointer cursor.
fn tree_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
    metrics: tokens::UiScaleMetrics,
) -> Result<StyleId, RegisterError> {
    let sp = tokens::spacing();
    let row_h = TREE_ROW.max(metrics.tree_row_height_px);
    let font_px = if metrics.ui_font_px == 13 { tokens::font_scale().base() } else { Px(f32::from(metrics.ui_font_px)) };
    let (base_bg, hover_bg, active_bg) = if selected {
        (colors.active_row, colors.active_row, colors.active_row)
    } else {
        (Color::TRANSPARENT, colors.list_hover, colors.list_selected_unfocused)
    };
    let layout = row(grow(), fixed(row_h), pad_lr(sp.s6().0, sp.s6().0), AlignItems::Center).with_gap(CONTROL_GAP);
    let paint = paint_box(base_bg, colors.text_body, font_px).with_corner_radii(Corners::all(Px(tokens::RADIUS_LIST_ROW)));
    let variants = hover_active(ov_bg_fg(hover_bg, colors.text_body), Some(ov_bg_fg(active_bg, colors.text_body)));
    interactive(setup, layout, paint, variants, CursorIcon::Pointer, Some(TransitionSpec::micro()))
}

/// Registers slim vertical scrollbar track and thumb styles shared across virtualized panes.
fn register_scrollbar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let track = container(
        setup,
        column(fixed(6.0), grow_min_zero(), no_padding(), AlignItems::Center),
        Color::TRANSPARENT,
        Color::TRANSPARENT,
        FONT_MICRO,
    )?;
    let thumb = interactive(
        setup,
        column(fixed(4.0), fixed(24.0), no_padding(), AlignItems::Stretch),
        PaintStyle::new()
            .with_background(ColorVal::literal(kpui::kit::with_alpha(colors.text_dim, 110.0 / 255.0)))
            .with_corner_radii(Corners::all(TIGHT_GAP)),
        hover_active(
            ov_bg(kpui::kit::with_alpha(colors.text_dim, 175.0 / 255.0)),
            Some(ov_bg(kpui::kit::with_alpha(colors.text_dim, 220.0 / 255.0))),
        ),
        CursorIcon::Pointer,
        Some(TransitionSpec::fast()),
    )?;
    Ok((track, thumb))
}

type ExplorerQuadTuple = (StyleId, StyleId, StyleId, StyleId, StyleId, StyleId, StyleId);

/// Registers Explorer selected/current rounded pill rows, inline rename box, and `6x6` dirty dots.
fn register_explorer_quads(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
    font_px: Px,
) -> Result<ExplorerQuadTuple, RegisterError> {
    let sp = tokens::spacing();
    let row_h = TREE_ROW.max(metrics.tree_row_height_px);
    let dark = is_dark(colors.card);
    let theme = if dark { UiTheme::Dark } else { UiTheme::Light };
    let selected_bg = explorer_selected_row_bg(theme, colors);
    let sel_fg = if dark { Color::WHITE } else { colors.text_body };
    let current_bg = kpui::kit::with_alpha(if dark { Color::WHITE } else { Color::BLACK }, if dark { 0.08 } else { 0.07 });
    let row_layout = row(grow(), fixed(row_h), pad_lr(sp.s6().0, sp.s6().0), AlignItems::Center).with_gap(CONTROL_GAP);
    let row_selected = intern(
        setup,
        StyleEntry::new()
            .with_layout(row_layout)
            .with_paint(paint_box(selected_bg, sel_fg, font_px).with_corner_radii(Corners::all(Px(tokens::RADIUS_LIST_ROW))))
            .with_cursor(CursorIcon::Pointer),
    )?;
    let row_current = interactive(
        setup,
        row_layout,
        paint_box(current_bg, colors.text_body, font_px).with_corner_radii(Corners::all(Px(tokens::RADIUS_LIST_ROW))),
        hover_active(
            ov_bg_fg(colors.list_hover, colors.text_body),
            Some(ov_bg_fg(colors.list_selected_unfocused, colors.text_body)),
        ),
        CursorIcon::Pointer,
        Some(TransitionSpec::micro()),
    )?;
    let input_h = (TREE_ROW - 2.0).max(18.0);
    let rename_input = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(grow_min_zero(), fixed(input_h), pad_lr(4.0, 4.0), AlignItems::Center).with_gap(Px(0.0)).with_overflow(clip_all()))
            .with_paint(paint_card(colors.input_bg, colors.text_body, colors.accent, Edges::all(Px(1.0)), tokens::radii().sm(), font_px))
            .with_cursor(CursorIcon::Text),
    )?;
    let rename_selection = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(Sizing::FitContent, fixed((input_h - 4.0).max(14.0)), no_padding(), AlignItems::Center).with_gap(Px(0.0)).with_flex_shrink(0.0))
            .with_paint(paint_box(colors.selection_bg, sel_fg, font_px).with_corner_radii(Corners::all(Px(2.0)))),
    )?;
    let dirty_dot_slot = intern(
        setup,
        StyleEntry::new().with_layout(
            row(fixed(EXPLORER_GIT_DOT_SLOT_PX), fixed((TREE_ROW - 2.0).max(16.0)), no_padding(), AlignItems::Center)
                .with_justify_content(JustifyContent::Center),
        ),
    )?;
    let dot = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, color| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(column(fixed(EXPLORER_GIT_DOT_PX), fixed(EXPLORER_GIT_DOT_PX), no_padding(), AlignItems::Stretch))
                .with_paint(PaintStyle::new().with_background(ColorVal::literal(color)).with_corner_radii(Corners::all(Px(EXPLORER_GIT_DOT_PX * 0.5)))),
        )
    };
    Ok((row_selected, row_current, rename_input, rename_selection, dirty_dot_slot, dot(setup, colors.accent)?, dot(setup, Color::WHITE)?))
}
