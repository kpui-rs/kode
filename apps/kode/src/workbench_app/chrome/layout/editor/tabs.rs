// @author kongweiguang
#![deny(unsafe_code)]

//! Editor `36px` flat tab bar with `3px` active accent indicator, trailing controls, and MRU styles.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintStyle, Px, Sizing, StyleEntry, StyleId,
    TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{
    AlignItems, ConstraintBounds, FontStyle, JustifyContent, TextOverflow,
};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::{self, FONT_TITLE, PANEL_INSET, TIGHT_GAP};
use super::super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::super::spec::{
    bottom_line, bordered, clip_all, hover_active, interactive, ov_bg_fg, pad_lr, paint_box,
    paint_card,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::tabs_state::{
    TAB_DIRTY_DOT_PX, TAB_DIVIDER_HEIGHT_PX, TAB_HEIGHT, TAB_ICON_SLOT_PX, TAB_MAX_WIDTH_PX,
    TAB_MIN_WIDTH_PX,
};
use crate::workbench_app::theme::ThemeColors;

/// Registered tab bar styles bundled cleanly for `EditorStyles`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabBarStyles {
    pub(crate) tabbar: StyleId,
    pub(crate) tabs_scroll: StyleId,
    pub(crate) tab: StyleId,
    pub(crate) tab_active: StyleId,
    pub(crate) tab_active_inactive: StyleId,
    pub(crate) tab_accent: StyleId,
    pub(crate) tab_accent_inactive: StyleId,
    pub(crate) tab_accent_idle: StyleId,
    pub(crate) tab_content: StyleId,
    pub(crate) tab_label: StyleId,
    pub(crate) tab_label_italic: StyleId,
    pub(crate) tab_close: StyleId,
    pub(crate) tab_dirty_dot: StyleId,
    pub(crate) tab_divider: StyleId,
    pub(crate) tab_nav_btn: StyleId,
    pub(crate) tab_actions: StyleId,
    pub(crate) seg_track: StyleId,
    pub(crate) seg_btn: StyleId,
    pub(crate) seg_btn_active: StyleId,
    pub(crate) seg_btn_disabled: StyleId,
    pub(crate) rename_input: StyleId,
    pub(crate) mru_card: StyleId,
    pub(crate) mru_row: StyleId,
    pub(crate) mru_row_selected: StyleId,
}

/// Scales the alpha channel of `color` by `factor` (`0.0..=1.0`).
fn with_alpha_factor(color: Color, factor: f32) -> Color {
    let [_, _, _, a] = color.to_rgba8_premul();
    kpui::kit::with_alpha(color, (f32::from(a) / 255.0) * factor.clamp(0.0, 1.0))
}

/// Shared outer flex layout for the `36px` editor tab bar shell.
pub(in crate::workbench_app::chrome) fn tabbar_layout() -> kpui::prelude::LayoutStyle {
    let s4 = tokens::spacing().s4().0;
    row(grow_min_zero(), fixed(TAB_HEIGHT), pad_lr(s4, s4), AlignItems::Center)
}

/// Shared vertical flex layout for every editor tab (`[content; 3px underline]`).
pub(in crate::workbench_app::chrome) fn tab_layout() -> kpui::prelude::LayoutStyle {
    let bounds = ConstraintBounds::new()
        .with_min_width(Px(TAB_MIN_WIDTH_PX))
        .with_max_width(Px(TAB_MAX_WIDTH_PX));
    // Keep Overflow::Clip on `tabs_scroll` ONLY so nested clips never bypass strip bounds.
    column(Sizing::FitContent, grow(), no_padding(), AlignItems::Stretch).with_bounds(bounds)
}

/// Shared `3px` bottom accent indicator layout inside every editor tab.
pub(in crate::workbench_app::chrome) fn tab_underline_layout() -> kpui::prelude::LayoutStyle {
    column(grow(), fixed(tokens::DOCK_TAB_UNDERLINE), no_padding(), AlignItems::Stretch)
}

/// Registers the `36px` flat tab bar, `80..200px` tabs, trailing controls, and MRU overlay.
#[allow(clippy::too_many_lines, reason = "Flat table registering all tab bar style handles")]
pub(super) fn register_tabs(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<TabBarStyles, RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = clip_all();
    let tl = tab_layout();
    let ul = tab_underline_layout();
    let tabbar = bordered(setup, tabbar_layout(), colors.dock, colors.text_body, colors.divider, bottom_line(1.0), Px(0.0), FONT_TITLE)?;
    let tabs_scroll = container(setup, row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip), colors.dock, colors.text_body, FONT_TITLE)?;
    let tab = interactive(
        setup, tl, paint_box(Color::TRANSPARENT, colors.text_muted, FONT_TITLE),
        hover_active(ov_bg_fg(colors.hover_row, colors.text_body), Some(ov_bg_fg(colors.active_row, colors.text_body))),
        CursorIcon::Pointer, Some(TransitionSpec::fast()),
    )?;
    let static_tab = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, bg, fg| {
        intern(setup, StyleEntry::new().with_layout(tl).with_paint(paint_box(bg, fg, FONT_TITLE)).with_cursor(CursorIcon::Pointer).with_transition(TransitionSpec::fast()))
    };
    let tab_active = static_tab(setup, colors.card, colors.text_body)?;
    let tab_active_inactive = static_tab(setup, Color::TRANSPARENT, colors.text_muted)?;
    let tab_accent = container(setup, ul, colors.accent_fill, colors.accent_fill, fs.sm())?;
    let tab_accent_inactive = container(setup, ul, colors.divider, colors.divider, fs.sm())?;
    let tab_accent_idle = container(setup, ul, Color::TRANSPARENT, Color::TRANSPARENT, fs.sm())?;
    let tab_content = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(grow_min_zero(), fixed(TAB_HEIGHT - tokens::DOCK_TAB_UNDERLINE), pad_lr(PANEL_INSET.0, PANEL_INSET.0), AlignItems::Center).with_gap(sp.s6()))
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)).with_foreground(ColorVal::INHERIT).with_font_size(FONT_TITLE)),
    )?;
    let label_l = row(grow_min_zero(), Sizing::FitContent, no_padding(), AlignItems::Center).with_text_overflow(TextOverflow::Ellipsis);
    let tab_label = intern(setup, StyleEntry::new().with_layout(label_l).with_paint(PaintStyle::new().with_foreground(ColorVal::INHERIT).with_font_size(FONT_TITLE)))?;
    let tab_label_italic = intern(setup, StyleEntry::new().with_layout(label_l).with_paint(PaintStyle::new().with_foreground(ColorVal::INHERIT).with_font_size(FONT_TITLE).with_font_style(FontStyle::Italic)))?;
    let tab_close = interactive(
        setup,
        row(fixed(TAB_ICON_SLOT_PX), fixed(TAB_ICON_SLOT_PX), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center),
        paint_box(Color::TRANSPARENT, colors.text_dim, fs.sm()).with_corner_radii(Corners::all(rad.sm())),
        hover_active(ov_bg_fg(colors.active_row, colors.text_body), Some(ov_bg_fg(colors.active_surface, colors.text_body))),
        CursorIcon::Pointer, Some(TransitionSpec::micro()),
    )?;
    let tab_dirty_dot = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(fixed(TAB_DIRTY_DOT_PX), fixed(TAB_DIRTY_DOT_PX), no_padding(), AlignItems::Center))
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(colors.accent)).with_corner_radii(Corners::all(Px(TAB_DIRTY_DOT_PX * 0.5)))),
    )?;
    let tab_divider = container(setup, column(fixed(1.0), fixed(TAB_DIVIDER_HEIGHT_PX), no_padding(), AlignItems::Center), colors.divider, colors.divider, Px(1.0))?;
    let tab_nav_btn = interactive(
        setup,
        row(fixed(24.0), fixed(24.0), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center).with_flex_shrink(0.0),
        PaintStyle::new().with_foreground(ColorVal::literal(colors.text_muted)).with_corner_radii(Corners::all(rad.md())),
        VariantSet::new().with_rule(StateMask::HOVER, ov_bg_fg(colors.hover_row, colors.text_body)),
        CursorIcon::Pointer, None,
    )?;
    let tab_actions = container(
        setup,
        row(Sizing::FitContent, grow(), pad_lr(sp.s4().0, 0.0), AlignItems::Center).with_gap(TIGHT_GAP).with_flex_shrink(0.0).with_overflow(clip),
        Color::TRANSPARENT, colors.text_muted, fs.sm(),
    )?;
    let seg_track = bordered(
        setup,
        row(Sizing::FitContent, fixed(24.0), Edges::all(TIGHT_GAP), AlignItems::Center).with_gap(Px(1.0)).with_flex_shrink(0.0),
        colors.input_bg, colors.text_body, colors.divider, Edges::all(Px(1.0)), rad.md(), fs.sm(),
    )?;
    let seg_btn = seg_button(setup, Color::TRANSPARENT, colors.text_muted, true)?;
    let seg_btn_active = seg_button(setup, colors.accent_fill, Color::WHITE, true)?;
    let seg_btn_disabled = seg_button(setup, Color::TRANSPARENT, with_alpha_factor(colors.text_muted, 0.35), false)?;
    let rename_input = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(fixed(128.0), fixed(22.0), pad_lr(sp.s6().0, sp.s6().0), AlignItems::Center).with_gap(sp.s6()).with_overflow(clip))
            .with_paint(paint_card(colors.input_bg, colors.text_body, colors.accent, Edges::all(Px(1.0)), rad.sm(), FONT_TITLE)),
    )?;
    let mru_card = bordered(
        setup,
        column(fixed(420.0), Sizing::FitContent, Edges::all(sp.s8()), AlignItems::Stretch).with_gap(TIGHT_GAP),
        colors.popup, colors.text_body, colors.popup_border, Edges::all(Px(1.0)), rad.lg(), fs.base(),
    )?;
    let mru_sel = with_alpha_factor(colors.accent_fill, 0.24);
    let mru_item = |setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>, bg| {
        intern(
            setup,
            StyleEntry::new()
                .with_layout(row(grow(), fixed(32.0), pad_lr(PANEL_INSET.0, PANEL_INSET.0), AlignItems::Center).with_gap(sp.s8()))
                .with_paint(paint_box(bg, colors.text_body, fs.base()).with_corner_radii(Corners::all(rad.md()))),
        )
    };
    let mru_row = mru_item(setup, Color::TRANSPARENT)?;
    let mru_row_selected = mru_item(setup, mru_sel)?;
    Ok(TabBarStyles {
        tabbar, tabs_scroll, tab, tab_active, tab_active_inactive,
        tab_accent, tab_accent_inactive, tab_accent_idle, tab_content,
        tab_label, tab_label_italic, tab_close, tab_dirty_dot, tab_divider,
        tab_nav_btn, tab_actions, seg_track, seg_btn, seg_btn_active,
        seg_btn_disabled, rename_input, mru_card, mru_row, mru_row_selected,
    })
}

fn seg_button(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    bg: Color,
    fg: Color,
    clickable: bool,
) -> Result<StyleId, RegisterError> {
    let mut entry = StyleEntry::new()
        .with_layout(row(fixed(24.0), fixed(20.0), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center))
        .with_paint(paint_box(bg, fg, tokens::font_scale().sm()).with_corner_radii(Corners::all(tokens::radii().sm())));
    if clickable {
        entry = entry.with_cursor(CursorIcon::Pointer);
    }
    intern(setup, entry)
}
