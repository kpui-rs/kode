// @author kongweiguang
#![deny(unsafe_code)]

//! Rounded card, pill toggle switch, compact sidebar, and badge styles for Settings.

mod buttons;
mod content;
mod dropdown;
mod frame;
mod scroll;
mod stepper;
mod switches;

pub(crate) use self::dropdown::DropdownStyles;
pub(crate) use self::stepper::StepperStyles;
#[cfg(test)]
pub(crate) use self::stepper::{
    STEPPER_BTN_WIDTH_PX, STEPPER_GAP_PX, STEPPER_INPUT_WIDTH_PX,
};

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
    self, CONTROL_GAP, FONT_STATUS, FONT_SUB_XS, FONT_TITLE, HEADER_TITLE_MAX_W,
    HEADER_TITLE_MIN_W, MICRO_GAP, PANEL_INSET, SETTINGS_SIDEBAR_MAX_W, SETTINGS_SIDEBAR_MIN_W,
    TIGHT_GAP,
};
use super::super::{card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Style handles shared by current and retained Settings render helpers.
#[allow(
    dead_code,
    reason = "Legacy settings render helpers retain their style handles"
)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct SettingsStyles {
    pub(crate) dialog: StyleId,
    pub(crate) right_pane: StyleId,
    pub(crate) body: StyleId,
    pub(crate) pane_divider: StyleId,
    pub(crate) breadcrumb: StyleId,
    pub(crate) breadcrumb_left: StyleId,
    pub(crate) breadcrumb_page: StyleId,
    pub(crate) history_btn: StyleId,
    pub(crate) titlebar: StyleId,
    pub(crate) title_group: StyleId,
    pub(crate) title_text: StyleId,
    pub(crate) title_close: StyleId,
    pub(crate) scroll_content: StyleId,
    pub(crate) scroll_track: StyleId,
    pub(crate) scroll_thumb: StyleId,
    pub(crate) sidebar_tree_viewport: StyleId,
    pub(crate) scroll_row: StyleId,
    pub(crate) keymap_row: StyleId,
    pub(crate) provenance_badge: StyleId,
    pub(crate) provenance_badge_override: StyleId,
    pub(crate) title_badge_group: StyleId,
    pub(crate) segment_btn: StyleId,
    pub(crate) segment_btn_active: StyleId,
    pub(crate) action_btn: StyleId,
    pub(crate) action_btn_primary: StyleId,
    pub(crate) action_btn_disabled: StyleId,
    pub(crate) footer_link: StyleId,
    pub(crate) footer_primary: StyleId,
    pub(crate) footer_secondary: StyleId,
    pub(crate) footer_secondary_disabled: StyleId,
    pub(crate) footer: StyleId,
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
    pub(crate) setting_row_highlighted: StyleId,
    pub(crate) setting_text_col: StyleId,
    pub(crate) setting_desc: StyleId,
    pub(crate) grid_col: StyleId,
    pub(crate) grid_row: StyleId,
    pub(crate) control_col: StyleId,
    pub(crate) compact_btn: StyleId,
    pub(crate) compact_btn_active: StyleId,
    pub(crate) switch_track_off: StyleId,
    pub(crate) switch_track_on: StyleId,
    pub(crate) switch_knob: StyleId,
    pub(crate) segmented_group: StyleId,
    pub(crate) quota_row: StyleId,
    pub(crate) dropdown: DropdownStyles,
    pub(crate) stepper: StepperStyles,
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
    register_for_ui_font(setup, colors, 13)
}

/// Registers Settings styles scaled to one `ui_font_size` tier (`12..=16 px`).
pub(crate) fn register_for_ui_font(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    ui_font_size: u8,
) -> Result<SettingsStyles, RegisterError> {
    let metrics = tokens::ui_scale_metrics(ui_font_size);
    let nav = register_sidebar(setup, colors, metrics)?;
    let shell = frame::register(setup, colors)?;
    let body = content::register_content_for_metrics(setup, colors, metrics)?;
    let scroll = scroll::register(setup, colors)?;
    let buttons = buttons::register_for_metrics(setup, colors, metrics)?;
    let (switch_track_off, switch_track_on, switch_knob, segmented_group) =
        register_controls(setup, colors)?;
    let dropdown = dropdown::register_for_metrics(setup, colors, metrics)?;
    let stepper = stepper::register_for_metrics(setup, colors, metrics)?;
    Ok(SettingsStyles {
        dialog: shell.dialog,
        right_pane: shell.right_pane,
        body: shell.body,
        pane_divider: shell.pane_divider,
        breadcrumb: shell.breadcrumb,
        breadcrumb_left: shell.breadcrumb_left,
        breadcrumb_page: shell.breadcrumb_page,
        history_btn: shell.history_btn,
        titlebar: shell.titlebar,
        title_group: shell.title_group,
        title_text: shell.title_text,
        title_close: shell.title_close,
        scroll_content: scroll.content,
        scroll_track: scroll.track,
        scroll_thumb: scroll.thumb,
        sidebar_tree_viewport: scroll.sidebar_tree_viewport,
        scroll_row: scroll.scroll_row,
        keymap_row: buttons.keymap_row,
        provenance_badge: buttons.provenance_badge,
        provenance_badge_override: buttons.provenance_badge_override,
        title_badge_group: buttons.title_badge_group,
        segment_btn: buttons.segment,
        segment_btn_active: buttons.segment_active,
        action_btn: buttons.action,
        action_btn_primary: buttons.action_primary,
        action_btn_disabled: buttons.action_disabled,
        footer_link: buttons.footer_link,
        footer_primary: buttons.footer_primary,
        footer_secondary: buttons.footer_secondary,
        footer_secondary_disabled: buttons.footer_secondary_disabled,
        footer: shell.footer,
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
        setting_row_highlighted: body.setting_row_highlighted,
        setting_text_col: body.setting_text_col,
        setting_desc: body.setting_desc,
        grid_col: body.grid_col,
        grid_row: body.grid_row,
        control_col: body.control_col,
        compact_btn: body.compact_btn,
        compact_btn_active: body.compact_btn_active,
        switch_track_off,
        switch_track_on,
        switch_knob,
        segmented_group,
        quota_row: body.quota_row,
        dropdown,
        stepper,
    })
}

/// Registers the compact `44px` header and `200px` clipped sidebar fitting all 16 categories.
fn register_sidebar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<SidebarStyles, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let (header, header_group, header_title, header_btn) = register_header(setup, colors)?;
    let clip = OverflowAxes::all(Overflow::Clip);
    // A fixed 240px IDE-style tree column leaves the content pane a stable two-tone edge.
    let nav_width = Sizing::Fixed(Px(
        240.0_f32.max(SETTINGS_SIDEBAR_MAX_W.0.max(SETTINGS_SIDEBAR_MIN_W.0))
    ));
    // Keep the search box pinned outside the clipped scrollable tree viewport below it.
    let sidebar = container(
        setup,
        column(
            nav_width,
            grow_min_zero(),
            Edges::all(sp.s8()),
            AlignItems::Stretch,
        )
        .with_gap(sp.s8())
        .with_overflow(OverflowAxes::all(Overflow::Clip)),
        colors.dock,
        colors.text_body,
        fs.sm(),
    )?;
    let (search_box, search_box_active) = register_search_boxes(setup, colors, metrics)?;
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
    let (nav_item, nav_item_active) = register_nav_items(setup, colors, metrics)?;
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

/// Registers idle and focused compact sidebar search input styles.
fn register_search_boxes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<(StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let font_px = if metrics.ui_font_px == 13 { FONT_STATUS } else { Px(f32::from(metrics.ui_font_px)) };
    let search_layout = row(
        grow(),
        fixed(metrics.settings_search_height_px),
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
                        .with_font_size(font_px),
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
                        .with_font_size(font_px),
                )
                .with_cursor(CursorIcon::Text)
                .with_transition(TransitionSpec::fast()),
        )?,
    ))
}

/// Registers sidebar navigation rows scaled to `metrics` (`12..=16 px`).
fn register_nav_items(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    metrics: tokens::UiScaleMetrics,
) -> Result<(StyleId, StyleId), RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let font_px = if metrics.ui_font_px == 13 { fs.sm() } else { Px(f32::from(metrics.ui_font_px)) };
    let nav_layout = row(
        grow(),
        fixed(metrics.settings_nav_item_height_px),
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
                        .with_font_size(font_px),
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
                        .with_background(ColorVal::literal(colors.active_row))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.accent_fill))
                        .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(0.0), Px(2.0)))
                        .with_corner_radii(Corners::all(CONTROL_GAP))
                        .with_font_size(font_px),
                )
                .with_variants(
                    VariantSet::new()
                        .with_rule(
                            StateMask::HOVER,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(colors.active_row)),
                        )
                        .with_rule(
                            StateMask::ACTIVE,
                            PaintOverride::new()
                                .with_background(ColorVal::literal(colors.active_surface)),
                        ),
                )
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::fast()),
        )?,
    ))
}

/// Registers pill toggle switch tracks, knob, and segmented selector container.
fn register_controls(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<(StyleId, StyleId, StyleId, StyleId), RegisterError> {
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
    Ok((
        switch_track_off,
        switch_track_on,
        switch_knob,
        segmented_group,
    ))
}
