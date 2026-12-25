// @author kongweiguang
#![deny(unsafe_code)]

//! Editor `32px` underline tab bar, `2px` focus/inactive indicators, edge fades, and MRU styles.

mod controls;

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, PaintOverride, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, ConstraintBounds, FontStyle, JustifyContent, TextOverflow};
use kpui::types::{Color, Corners, StateMask};

use super::super::super::tokens::{self, FONT_TITLE, PANEL_INSET};
use super::super::super::{column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::tabs_state::{
    TAB_DIRTY_DOT_PX, TAB_DIVIDER_HEIGHT_PX, TAB_EDGE_FADE_PX, TAB_HEIGHT, TAB_ICON_SLOT_PX,
    TAB_MAX_WIDTH_PX, TAB_MIN_WIDTH_PX, TAB_UNDERLINE_PX,
};
use crate::workbench_app::theme::ThemeColors;

/// Registered WP-C3 tab bar styles bundled cleanly for `EditorStyles`.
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
    pub(crate) tab_fade_left: StyleId,
    pub(crate) tab_fade_right: StyleId,
    pub(crate) tab_nav_btn: StyleId,
    pub(crate) tab_nav_btn_disabled: StyleId,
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

/// Scales the premultiplied RGBA channels of `color` by `factor` (`0.0..=1.0`) for dimming.
pub(super) fn with_alpha_factor(color: Color, factor: f32) -> Color {
    let [pr, pg, pb, a] = color.to_rgba8_premul();
    let f = factor.clamp(0.0, 1.0);
    let na = ((f32::from(a) * f).round() as u32).min(255) as u8;
    let nr = ((f32::from(pr) * f).round() as u32).min(u32::from(na)) as u8;
    let ng = ((f32::from(pg) * f).round() as u32).min(u32::from(na)) as u8;
    let nb = ((f32::from(pb) * f).round() as u32).min(u32::from(na)) as u8;
    Color::from_rgba8_premul(nr, ng, nb, na)
}

/// Registers the `32px` underline tab bar, `80..180px` tabs, `24px` edge fades, and MRU overlay.
pub(super) fn register_tabs(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<TabBarStyles, RegisterError> {
    let tab_bounds = ConstraintBounds::new()
        .with_min_width(Px(TAB_MIN_WIDTH_PX))
        .with_max_width(Px(TAB_MAX_WIDTH_PX));
    let tab_accent_dim = with_alpha_factor(colors.accent, 0.5);
    let tab_fill_focused = colors.card;
    let tab_fill_inactive = with_alpha_factor(colors.card, 0.5);
    let (tabbar, tabs_scroll, tab, tab_active, tab_active_inactive) =
        register_tab_shell(setup, colors, tab_bounds, tab_fill_focused, tab_fill_inactive)?;
    let (
        tab_accent,
        tab_accent_inactive,
        tab_accent_idle,
        tab_content,
        tab_label,
        tab_label_italic,
        tab_close,
        tab_dirty_dot,
        tab_divider,
        tab_fade_left,
        tab_fade_right,
    ) = register_tab_items(setup, colors, tab_accent_dim)?;
    let ctrl = controls::register_controls_and_mru(setup, colors)?;

    Ok(TabBarStyles {
        tabbar,
        tabs_scroll,
        tab,
        tab_active,
        tab_active_inactive,
        tab_accent,
        tab_accent_inactive,
        tab_accent_idle,
        tab_content,
        tab_label,
        tab_label_italic,
        tab_close,
        tab_dirty_dot,
        tab_divider,
        tab_fade_left,
        tab_fade_right,
        tab_nav_btn: ctrl.tab_nav_btn,
        tab_nav_btn_disabled: ctrl.tab_nav_btn_disabled,
        tab_actions: ctrl.tab_actions,
        seg_track: ctrl.seg_track,
        seg_btn: ctrl.seg_btn,
        seg_btn_active: ctrl.seg_btn_active,
        seg_btn_disabled: ctrl.seg_btn_disabled,
        rename_input: ctrl.rename_input,
        mru_card: ctrl.mru_card,
        mru_row: ctrl.mru_row,
        mru_row_selected: ctrl.mru_row_selected,
    })
}

#[allow(
    clippy::too_many_lines,
    reason = "Flat style registration entries for tab bar shell and active/inactive variants"
)]
fn register_tab_shell(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    tab_bounds: ConstraintBounds,
    tab_fill_focused: Color,
    tab_fill_inactive: Color,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let tab_layout = column(
        Sizing::FitContent,
        grow(),
        no_padding(),
        AlignItems::Stretch,
    )
    .with_bounds(tab_bounds);
    Ok((
        intern(
            setup,
            StyleEntry::new()
                .with_layout(row(
                    grow_min_zero(),
                    fixed(TAB_HEIGHT),
                    Edges::new(Px(0.0), sp.s4(), Px(0.0), sp.s4()),
                    AlignItems::Center,
                ))
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.dock))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.divider))
                        .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)))
                        .with_font_size(FONT_TITLE),
                ),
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
            FONT_TITLE,
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(tab_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_muted))
                        .with_font_size(FONT_TITLE),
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
                .with_layout(tab_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(tab_fill_focused))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_font_size(FONT_TITLE),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(tab_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(tab_fill_inactive))
                        .with_foreground(ColorVal::literal(colors.text_muted))
                        .with_font_size(FONT_TITLE),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?,
    ))
}

#[allow(
    clippy::type_complexity,
    clippy::too_many_lines,
    reason = "Flat style registration entries for tab underlines, labels, slots, and edge fades"
)]
fn register_tab_items(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    tab_accent_dim: Color,
) -> Result<
    (
        StyleId,
        StyleId,
        StyleId,
        StyleId,
        StyleId,
        StyleId,
        StyleId,
        StyleId,
        StyleId,
        StyleId,
        StyleId,
    ),
    RegisterError,
> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let underline_layout = column(
        grow(),
        fixed(TAB_UNDERLINE_PX),
        no_padding(),
        AlignItems::Stretch,
    );
    let fade_transparent = with_alpha_factor(colors.dock, 0.0);
    Ok((
        container(
            setup,
            underline_layout,
            colors.tab_underline,
            colors.tab_underline,
            fs.sm(),
        )?,
        container(
            setup,
            underline_layout,
            tab_accent_dim,
            tab_accent_dim,
            fs.sm(),
        )?,
        container(
            setup,
            underline_layout,
            Color::TRANSPARENT,
            Color::TRANSPARENT,
            fs.sm(),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        grow_min_zero(),
                        fixed(TAB_HEIGHT - TAB_UNDERLINE_PX),
                        Edges::new(Px(0.0), PANEL_INSET, Px(0.0), PANEL_INSET),
                        AlignItems::Center,
                    )
                    .with_gap(sp.s6()),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::INHERIT)
                        .with_font_size(FONT_TITLE),
                ),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        grow_min_zero(),
                        Sizing::FitContent,
                        no_padding(),
                        AlignItems::Center,
                    )
                    .with_text_overflow(TextOverflow::Ellipsis),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::INHERIT)
                        .with_font_size(FONT_TITLE),
                ),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        grow_min_zero(),
                        Sizing::FitContent,
                        no_padding(),
                        AlignItems::Center,
                    )
                    .with_text_overflow(TextOverflow::Ellipsis),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::INHERIT)
                        .with_font_size(FONT_TITLE)
                        .with_font_style(FontStyle::Italic),
                ),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    row(
                        fixed(TAB_ICON_SLOT_PX),
                        fixed(TAB_ICON_SLOT_PX),
                        no_padding(),
                        AlignItems::Center,
                    )
                    .with_justify_content(JustifyContent::Center),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_dim))
                        .with_corner_radii(Corners::all(rad.sm()))
                        .with_font_size(fs.sm()),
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
        intern(
            setup,
            StyleEntry::new()
                .with_layout(row(
                    fixed(TAB_DIRTY_DOT_PX),
                    fixed(TAB_DIRTY_DOT_PX),
                    no_padding(),
                    AlignItems::Center,
                ))
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.accent))
                        .with_corner_radii(Corners::all(Px(TAB_DIRTY_DOT_PX * 0.5))),
                ),
        )?,
        container(
            setup,
            column(
                fixed(1.0),
                fixed(TAB_DIVIDER_HEIGHT_PX),
                no_padding(),
                AlignItems::Center,
            ),
            colors.divider,
            colors.divider,
            Px(1.0),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(row(
                    fixed(TAB_EDGE_FADE_PX),
                    grow(),
                    no_padding(),
                    AlignItems::Stretch,
                ))
                .with_paint(
                    PaintStyle::new().with_vertical_gradient(
                        ColorVal::literal(colors.dock),
                        ColorVal::literal(fade_transparent),
                    ),
                ),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(row(
                    fixed(TAB_EDGE_FADE_PX),
                    grow(),
                    no_padding(),
                    AlignItems::Stretch,
                ))
                .with_paint(
                    PaintStyle::new().with_vertical_gradient(
                        ColorVal::literal(fade_transparent),
                        ColorVal::literal(colors.dock),
                    ),
                ),
        )?,
    ))
}
