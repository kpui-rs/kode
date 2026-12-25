// @author kongweiguang
#![deny(unsafe_code)]

//! Rounded card, pill toggle switch, 2×4 theme grid, compact sidebar, and badge styles for Settings.

mod content;
mod switches;

pub(crate) use self::content::ThemeSwatchStyles;

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, Px, Sizing, StyleEntry, StyleId,
    TransitionSpec, ValueState,
};
use kpui::style::{
    AlignItems, JustifyContent, Overflow, OverflowAxes, PaintOverride, PaintStyle, VariantSet,
};
use kpui::types::{Color, Corners, StateMask};

use super::super::tokens::{
    self, FONT_STATUS, FONT_SUB_XS, FONT_TITLE, HEADER_TITLE_MAX_W, HEADER_TITLE_MIN_W,
    SETTINGS_SIDEBAR_MAX_W, SETTINGS_SIDEBAR_MIN_W, TIGHT_GAP, MICRO_GAP, CONTROL_GAP, PANEL_INSET,
    TRUST_BADGE_MAX_W, TRUST_BADGE_MIN_W,
};
use super::super::{card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Style handles shared across the 16-category `800×560` Settings Center overlay.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SettingsStyles {
    pub(crate) header: StyleId,
    pub(crate) header_group: StyleId,
    pub(crate) header_title: StyleId,
    pub(crate) header_btn: StyleId,
    pub(crate) sidebar: StyleId,
    pub(crate) search_box: StyleId,
    pub(crate) search_box_active: StyleId,
    pub(crate) group_label: StyleId,
    pub(crate) nav_item: StyleId,
    pub(crate) nav_item_active: StyleId,
    pub(crate) main_col: StyleId,
    pub(crate) section_card: StyleId,
    pub(crate) setting_row: StyleId,
    pub(crate) setting_text_col: StyleId,
    pub(crate) grid_col: StyleId,
    pub(crate) grid_row: StyleId,
    pub(crate) theme_card: StyleId,
    pub(crate) theme_card_active: StyleId,
    pub(crate) theme_swatches: [ThemeSwatchStyles; 8],
    pub(crate) compact_btn: StyleId,
    pub(crate) compact_btn_active: StyleId,
    pub(crate) switch_track_off: StyleId,
    pub(crate) switch_track_on: StyleId,
    pub(crate) switch_knob: StyleId,
    pub(crate) segmented_group: StyleId,
    pub(crate) trust_badge_locked: StyleId,
    pub(crate) trust_badge_ok: StyleId,
    pub(crate) quota_row: StyleId,
}

struct SidebarStyles {
    header: StyleId,
    header_group: StyleId,
    header_title: StyleId,
    header_btn: StyleId,
    sidebar: StyleId,
    search_box: StyleId,
    search_box_active: StyleId,
    group_label: StyleId,
    nav_item: StyleId,
    nav_item_active: StyleId,
}

/// Registers every Settings card, 2×4 theme swatch grid, switch, badge, and sidebar style.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<SettingsStyles, RegisterError> {
    let nav = register_sidebar(setup, colors)?;
    let body = content::register_content(setup, colors)?;
    let (
        switch_track_off,
        switch_track_on,
        switch_knob,
        segmented_group,
        trust_badge_locked,
        trust_badge_ok,
    ) = register_controls(setup, colors)?;
    Ok(SettingsStyles {
        header: nav.header,
        header_group: nav.header_group,
        header_title: nav.header_title,
        header_btn: nav.header_btn,
        sidebar: nav.sidebar,
        search_box: nav.search_box,
        search_box_active: nav.search_box_active,
        group_label: nav.group_label,
        nav_item: nav.nav_item,
        nav_item_active: nav.nav_item_active,
        main_col: body.main_col,
        section_card: body.section_card,
        setting_row: body.setting_row,
        setting_text_col: body.setting_text_col,
        grid_col: body.grid_col,
        grid_row: body.grid_row,
        theme_card: body.theme_card,
        theme_card_active: body.theme_card_active,
        theme_swatches: body.theme_swatches,
        compact_btn: body.compact_btn,
        compact_btn_active: body.compact_btn_active,
        switch_track_off,
        switch_track_on,
        switch_knob,
        segmented_group,
        trust_badge_locked,
        trust_badge_ok,
        quota_row: body.quota_row,
    })
}

/// Registers the compact `44px` header and `200px` clipped sidebar fitting all 16 categories.
fn register_sidebar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<SidebarStyles, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let (header, header_group, header_title, header_btn) = register_header(setup, colors)?;
    let clip = OverflowAxes::all(Overflow::Clip);
    let nav_width = Sizing::Grow {
        weight: 1.0,
        min: Some(SETTINGS_SIDEBAR_MIN_W),
        max: Some(SETTINGS_SIDEBAR_MAX_W),
    };
    let sidebar = container(
        setup,
        column(
            nav_width,
            grow_min_zero(),
            Edges::all(sp.s6()),
            AlignItems::Stretch,
        )
        .with_gap(Px(1.0))
        .with_overflow(clip),
        colors.dock,
        colors.text_body,
        fs.sm(),
    )?;
    let (search_box, search_box_active) = register_search_boxes(setup, colors)?;
    let group_label = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                row(
                    grow(),
                    fixed(15.0),
                    Edges::new(TIGHT_GAP, sp.s6(), Px(0.0), sp.s8()),
                    AlignItems::Center,
                )
                .with_overflow(clip),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.text_dim))
                    .with_font_size(FONT_SUB_XS),
            ),
    )?;
    let (nav_item, nav_item_active) = register_nav_items(setup, colors)?;
    Ok(SidebarStyles {
        header,
        header_group,
        header_title,
        header_btn,
        sidebar,
        search_box,
        search_box_active,
        group_label,
        nav_item,
        nav_item_active,
    })
}

fn register_header(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let clip = OverflowAxes::all(Overflow::Clip);
    let header = card(
        setup,
        row(
            grow(),
            fixed(44.0),
            Edges::new(Px(0.0), PANEL_INSET, Px(0.0), sp.s16()),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::SpaceBetween)
        .with_overflow(clip),
        colors.dock,
        colors.text_body,
        fs.base(),
        colors.divider,
        Px(0.0),
    )?;
    let header_group = container(
        setup,
        row(
            Sizing::FitContent,
            Sizing::FitContent,
            no_padding(),
            AlignItems::Center,
        )
        .with_gap(sp.s6()),
        Color::TRANSPARENT,
        colors.text_body,
        FONT_TITLE,
    )?;
    let header_title = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::MinMax {
                        min: HEADER_TITLE_MIN_W,
                        max: HEADER_TITLE_MAX_W,
                    })
                    .with_height(Sizing::FitContent),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(fs.base()),
            ),
    )?;
    let header_btn =
        content::compact_button_style(setup, colors, false, Sizing::FitContent, 24.0, 8.0)?;
    Ok((header, header_group, header_title, header_btn))
}

/// Registers idle and focused compact sidebar search input styles (`26px`).
fn register_search_boxes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let search_layout = row(
        grow(),
        fixed(26.0),
        Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s8()),
        AlignItems::Center,
    )
    .with_gap(CONTROL_GAP)
    .with_overflow(OverflowAxes::all(Overflow::Clip));
    Ok((
        intern(
            setup,
            StyleEntry::new()
                .with_layout(search_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.input_bg))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.input_border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(rad.md()))
                        .with_font_size(FONT_STATUS),
                )
                .with_variants(VariantSet::new().with_rule(
                    StateMask::HOVER,
                    PaintOverride::new().with_border_color(ColorVal::literal(colors.border_hover)),
                ))
                .with_cursor(CursorIcon::Text)
                .with_transition(TransitionSpec::fast()),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(search_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.input_bg))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.accent))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(rad.md()))
                        .with_font_size(FONT_STATUS),
                )
                .with_cursor(CursorIcon::Text)
                .with_transition(TransitionSpec::fast()),
        )?,
    ))
}

/// Registers compact `22px` sidebar navigation rows so all 16 categories fit inside `516px`.
fn register_nav_items(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let nav_layout = row(
        grow(),
        fixed(22.0),
        Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
        AlignItems::Center,
    )
    .with_gap(sp.s6())
    .with_overflow(OverflowAxes::all(Overflow::Clip));
    Ok((
        intern(
            setup,
            StyleEntry::new()
                .with_layout(nav_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_muted))
                        .with_corner_radii(Corners::all(CONTROL_GAP))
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
                .with_transition(TransitionSpec::fast()),
        )?,
        intern(
            setup,
            StyleEntry::new()
                .with_layout(nav_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(colors.accent_fill))
                        .with_foreground(ColorVal::literal(Color::WHITE))
                        .with_corner_radii(Corners::all(CONTROL_GAP))
                        .with_font_size(fs.sm()),
                )
                .with_variants(
                    VariantSet::new()
                        .with_rule(
                            StateMask::HOVER,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(colors.accent_hover)),
                        )
                        .with_rule(
                            StateMask::ACTIVE,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(colors.accent_active)),
                        ),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?,
    ))
}

/// Registers pill toggle switch tracks/knob, segmented selector container, and trust badges.
fn register_controls(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let (switch_track_off, switch_track_on, switch_knob) =
        switches::register_switches(setup, colors)?;
    let segmented_group = card(
        setup,
        row(
            Sizing::FitContent,
            Sizing::FitContent,
            Edges::all(MICRO_GAP),
            AlignItems::Center,
        )
        .with_gap(sp.s4())
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        colors.input_bg,
        colors.text_body,
        FONT_STATUS,
        colors.input_border,
        rad.lg(),
    )?;
    let badge_layout = row(
        Sizing::MinMax {
            min: TRUST_BADGE_MIN_W,
            max: TRUST_BADGE_MAX_W,
        },
        fixed(20.0),
        Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s8()),
        AlignItems::Center,
    )
    .with_justify_content(JustifyContent::Center);
    let trust_badge_locked = card(
        setup,
        badge_layout,
        kpui::kit::with_alpha(colors.warn, 36.0 / 255.0),
        colors.warn,
        FONT_SUB_XS,
        colors.warn,
        rad.md(),
    )?;
    let trust_badge_ok = card(
        setup,
        badge_layout,
        kpui::kit::with_alpha(colors.git_a, 36.0 / 255.0),
        colors.git_a,
        FONT_SUB_XS,
        colors.git_a,
        rad.md(),
    )?;
    Ok((
        switch_track_off,
        switch_track_on,
        switch_knob,
        segmented_group,
        trust_badge_locked,
        trust_badge_ok,
    ))
}
