// @author kongweiguang
#![deny(unsafe_code)]

//! Rounded card, pill toggle switch, segmented selector, and badge styles for Settings.

mod switches;

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, Px, Sizing, StyleEntry, StyleId,
    TransitionSpec, ValueState,
};
use kpui::style::{AlignItems, JustifyContent, PaintOverride, PaintStyle, VariantSet};
use kpui::types::{Color, Corners, StateMask};

use super::super::{card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::{ThemeColors, rgba};

/// Style handles shared across the nine-category `900×600` Settings overlay.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SettingsStyles {
    pub(crate) header: StyleId,
    pub(crate) header_group: StyleId,
    pub(crate) header_title: StyleId,
    pub(crate) sidebar: StyleId,
    pub(crate) search_box: StyleId,
    pub(crate) search_box_active: StyleId,
    pub(crate) nav_item: StyleId,
    pub(crate) nav_item_active: StyleId,
    pub(crate) main_col: StyleId,
    pub(crate) section_card: StyleId,
    pub(crate) setting_row: StyleId,
    pub(crate) setting_text_col: StyleId,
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
    sidebar: StyleId,
    search_box: StyleId,
    search_box_active: StyleId,
    nav_item: StyleId,
    nav_item_active: StyleId,
}

/// Registers every Winc-grade Settings card, switch, badge, and sidebar control style.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<SettingsStyles, RegisterError> {
    let nav = register_sidebar(setup, colors)?;
    let (main_col, section_card, setting_row, setting_text_col, quota_row) =
        register_content(setup, colors)?;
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
        sidebar: nav.sidebar,
        search_box: nav.search_box,
        search_box_active: nav.search_box_active,
        nav_item: nav.nav_item,
        nav_item_active: nav.nav_item_active,
        main_col,
        section_card,
        setting_row,
        setting_text_col,
        switch_track_off,
        switch_track_on,
        switch_knob,
        segmented_group,
        trust_badge_locked,
        trust_badge_ok,
        quota_row,
    })
}

/// Registers the Settings header, `212px` sidebar, search bar, and navigation items.
fn register_sidebar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<SidebarStyles, RegisterError> {
    let nav_width = Sizing::Grow {
        weight: 1.0,
        min: Some(Px(168.0)),
        max: Some(Px(212.0)),
    };
    let header = card(
        setup,
        row(
            grow(),
            fixed(44.0),
            Edges::new(Px(0.0), Px(14.0), Px(0.0), Px(18.0)),
            AlignItems::Center,
        )
        .with_justify_content(JustifyContent::SpaceBetween),
        colors.dock,
        colors.text_body,
        Px(14.0),
        colors.divider,
        Px(0.0),
    )?;
    // Use generous gap and explicit minimum title width because intrinsic text sizing
    // underestimates full-width CJK glyph advances.
    let header_group = container(
        setup,
        row(
            Sizing::FitContent,
            Sizing::FitContent,
            Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(0.0)),
            AlignItems::Center,
        )
        .with_gap(Px(10.0)),
        Color::TRANSPARENT,
        colors.text_body,
        Px(13.0),
    )?;
    let header_title = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::MinMax {
                        min: Px(34.0),
                        max: Px(64.0),
                    })
                    .with_height(Sizing::FitContent)
                    .with_padding(Edges::new(Px(0.0), Px(4.0), Px(0.0), Px(0.0))),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_font_size(Px(13.0)),
            ),
    )?;
    let sidebar = container(
        setup,
        column(nav_width, grow(), Edges::all(Px(10.0)), AlignItems::Stretch).with_gap(Px(4.0)),
        colors.dock,
        colors.text_body,
        Px(12.5),
    )?;
    let (search_box, search_box_active) = register_search_boxes(setup, colors)?;
    let (nav_item, nav_item_active) = register_nav_items(setup, colors)?;
    Ok(SidebarStyles {
        header,
        header_group,
        header_title,
        sidebar,
        search_box,
        search_box_active,
        nav_item,
        nav_item_active,
    })
}

/// Registers idle and focused sidebar search input styles.
fn register_search_boxes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let search_layout = row(
        grow(),
        fixed(30.0),
        Edges::new(Px(0.0), Px(8.0), Px(0.0), Px(10.0)),
        AlignItems::Center,
    )
    .with_gap(Px(6.0));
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
                        .with_corner_radii(Corners::all(Px(8.0)))
                        .with_font_size(Px(12.0)),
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
                        .with_corner_radii(Corners::all(Px(8.0)))
                        .with_font_size(Px(12.0)),
                )
                .with_cursor(CursorIcon::Text)
                .with_transition(TransitionSpec::fast()),
        )?,
    ))
}

/// Registers idle and selected sidebar navigation item styles.
fn register_nav_items(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId), RegisterError> {
    let hover = VariantSet::new()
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
        );
    let nav_layout = row(
        grow(),
        fixed(30.0),
        Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
        AlignItems::Center,
    )
    .with_gap(Px(8.0));
    Ok((
        intern(
            setup,
            StyleEntry::new()
                .with_layout(nav_layout)
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(Color::TRANSPARENT))
                        .with_foreground(ColorVal::literal(colors.text_muted))
                        .with_corner_radii(Corners::all(Px(6.0)))
                        .with_font_size(Px(12.5)),
                )
                .with_variants(hover)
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
                        .with_border_color(ColorVal::literal(colors.accent_fill))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(Px(6.0)))
                        .with_font_size(Px(12.5)),
                )
                .with_variants(
                    VariantSet::new()
                        .with_rule(
                            StateMask::HOVER,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(colors.accent_hover))
                                .with_border_color(ColorVal::literal(colors.accent_hover)),
                        )
                        .with_rule(
                            StateMask::ACTIVE,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(colors.accent_active))
                                .with_border_color(ColorVal::literal(colors.accent_active)),
                        ),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?,
    ))
}

/// Registers content column, rounded section card, setting row, and info row styles.
fn register_content(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let main_col = container(
        setup,
        column(
            grow(),
            grow_min_zero(),
            Edges::new(Px(16.0), Px(20.0), Px(16.0), Px(20.0)),
            AlignItems::Stretch,
        )
        .with_gap(Px(12.0)),
        colors.popup,
        colors.text_body,
        Px(13.0),
    )?;
    let section_card = card(
        setup,
        column(
            grow(),
            Sizing::FitContent,
            Edges::new(Px(12.0), Px(14.0), Px(12.0), Px(14.0)),
            AlignItems::Stretch,
        )
        .with_gap(Px(10.0)),
        colors.card,
        colors.text_body,
        Px(12.5),
        colors.popup_border,
        Px(10.0),
    )?;
    let setting_row = container(
        setup,
        row(grow(), Sizing::FitContent, no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween)
            .with_gap(Px(12.0)),
        Color::TRANSPARENT,
        colors.text_body,
        Px(12.5),
    )?;
    let setting_text_col = container(
        setup,
        column(
            grow(),
            Sizing::FitContent,
            no_padding(),
            AlignItems::Stretch,
        )
        .with_gap(Px(2.0)),
        Color::TRANSPARENT,
        colors.text_body,
        Px(12.5),
    )?;
    let quota_row = container(
        setup,
        row(grow(), fixed(22.0), no_padding(), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween)
            .with_gap(Px(8.0)),
        Color::TRANSPARENT,
        colors.text_muted,
        Px(12.0),
    )?;
    Ok((
        main_col,
        section_card,
        setting_row,
        setting_text_col,
        quota_row,
    ))
}

/// Registers pill toggle switch tracks/knob, segmented selector container, and trust badges.
fn register_controls(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId, StyleId, StyleId), RegisterError> {
    let (switch_track_off, switch_track_on, switch_knob) =
        switches::register_switches(setup, colors)?;
    let segmented_group = card(
        setup,
        row(
            Sizing::FitContent,
            Sizing::FitContent,
            Edges::all(Px(3.0)),
            AlignItems::Center,
        )
        .with_gap(Px(4.0)),
        colors.input_bg,
        colors.text_body,
        Px(12.0),
        colors.input_border,
        Px(8.0),
    )?;
    // Reserve minimum pill width and symmetric side padding so 3-char CJK badges never
    // clip or drift right under half-width intrinsic text estimation.
    let badge_layout = row(
        Sizing::MinMax {
            min: Px(56.0),
            max: Px(96.0),
        },
        fixed(22.0),
        Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)),
        AlignItems::Center,
    )
    .with_justify_content(JustifyContent::Start);
    let trust_badge_locked = card(
        setup,
        badge_layout,
        rgba(0xe5, 0xbe, 0x6a, 36),
        colors.warn,
        Px(11.0),
        colors.warn,
        Px(6.0),
    )?;
    let trust_badge_ok = card(
        setup,
        badge_layout,
        rgba(0x63, 0xc2, 0xa3, 36),
        colors.git_a,
        Px(11.0),
        colors.git_a,
        Px(6.0),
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
