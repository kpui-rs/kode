// @author kongweiguang
#![deny(unsafe_code)]

//! Rounded card, pill toggle switch, compact sidebar, and badge styles for Settings.

mod buttons;
mod content;
mod dropdown;
mod forms;
mod frame;
mod plugins;

pub(crate) use self::dropdown::DropdownStyles;
pub(crate) use self::forms::{FormStyles, StepperStyles};
#[cfg(test)]
pub(crate) use self::forms::{STEPPER_BTN_WIDTH_PX, STEPPER_GAP_PX, STEPPER_INPUT_WIDTH_PX};
pub(crate) use self::plugins::{PLUGIN_TILE_COUNT, PluginPageStyles};

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, Px, Sizing, StyleEntry, StyleId,
    TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, PaintOverride, PaintStyle};
use kpui::types::{Color, Corners, StateMask};

use super::super::tokens::{
    self, CONTROL_GAP, FONT_MICRO, FONT_SUB_XS, FONT_TITLE, HEADER_TITLE_MAX_W,
    HEADER_TITLE_MIN_W, MICRO_GAP, PANEL_INSET, SETTINGS_SIDEBAR_MAX_W, SETTINGS_SIDEBAR_MIN_W,
    TIGHT_GAP,
};
use super::super::{card, column, container, fixed, grow, grow_min_zero, intern, no_padding, row};
use super::spec::{clip_all, edges, hover_active, interactive, ov_bg_fg, pad_lr, paint_card, ui_font};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Style handles shared by current and retained Settings render helpers.
#[allow(dead_code, reason = "Legacy settings render helpers retain their style handles")]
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
    pub(crate) form: FormStyles,
    pub(crate) plugins: PluginPageStyles,
}

/// Registers every Settings card, 2×4 theme swatch grid, switch, badge, and sidebar style.
pub(crate) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<SettingsStyles, RegisterError> {
    register_for_ui_font(setup, colors, 13)
}

/// Registers Settings styles scaled to one `ui_font_size` tier (`12..=16 px`).
#[allow(clippy::too_many_lines, reason = "Flat table registering all Settings style handles")]
pub(crate) fn register_for_ui_font(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    ui_font_size: u8,
) -> Result<SettingsStyles, RegisterError> {
    let metrics = tokens::ui_scale_metrics(ui_font_size);
    let sp = tokens::spacing();
    let rad = tokens::radii();
    let fs = tokens::font_scale();
    let clip = clip_all();
    let font_px = ui_font(metrics);

    let shell = frame::register(setup, colors)?;
    let body = content::register_content_for_metrics(setup, colors, metrics)?;
    let btns = buttons::register_for_metrics(setup, colors, metrics)?;
    let dropdown = dropdown::register_for_metrics(setup, colors, metrics)?;
    let (form, stepper) = forms::register_form_and_stepper(setup, colors, metrics)?;
    let plugins = plugins::register_plugin_styles(setup, colors, metrics)?;

    // Header & sidebar
    let header = card(
        setup,
        row(grow(), fixed(44.0), pad_lr(sp.s16().0, PANEL_INSET.0), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween).with_overflow(clip),
        colors.dock, colors.text_body, fs.base(), colors.divider, Px(0.0),
    )?;
    let header_group = container(setup, row(Sizing::FitContent, Sizing::FitContent, no_padding(), AlignItems::Center).with_gap(sp.s6()), Color::TRANSPARENT, colors.text_body, FONT_TITLE)?;
    let header_title = intern(
        setup,
        StyleEntry::new()
            .with_layout(LayoutStyle::new().with_width(Sizing::MinMax { min: HEADER_TITLE_MIN_W, max: HEADER_TITLE_MAX_W }).with_height(Sizing::FitContent))
            .with_paint(PaintStyle::new().with_foreground(ColorVal::literal(colors.text_body)).with_font_size(fs.base())),
    )?;
    let header_btn = content::compact_button_style(setup, colors, false, Sizing::FitContent, 24.0, 8.0)?;
    let nav_w = Sizing::Fixed(Px(240.0_f32.max(SETTINGS_SIDEBAR_MAX_W.0.max(SETTINGS_SIDEBAR_MIN_W.0))));
    let sidebar = container(
        setup,
        column(nav_w, grow_min_zero(), edges(sp.s8().0, 0.0, sp.s8().0, 0.0), AlignItems::Stretch).with_gap(sp.s8()).with_overflow(clip),
        colors.dock, colors.text_body, fs.sm(),
    )?;
    let search_l = row(grow(), fixed(metrics.settings_search_height_px), pad_lr(sp.s8().0, sp.s6().0), AlignItems::Center).with_gap(CONTROL_GAP).with_overflow(clip);
    let search_box = interactive(
        setup, search_l,
        paint_card(colors.input_bg, colors.text_body, colors.input_border, Edges::all(Px(1.0)), rad.md(), font_px),
        VariantSet::new().with_rule(StateMask::HOVER, PaintOverride::new().with_border_color(ColorVal::literal(colors.border_hover))),
        CursorIcon::Text, Some(TransitionSpec::fast()),
    )?;
    let search_box_active = intern(
        setup,
        StyleEntry::new()
            .with_layout(search_l)
            .with_paint(paint_card(colors.input_bg, colors.text_body, colors.accent, Edges::all(Px(1.0)), rad.md(), font_px))
            .with_cursor(CursorIcon::Text)
            .with_transition(TransitionSpec::fast()),
    )?;
    let group_label = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(grow(), fixed(15.0), edges(TIGHT_GAP.0, sp.s6().0, 0.0, sp.s8().0), AlignItems::Center).with_overflow(clip))
            .with_paint(PaintStyle::new().with_foreground(ColorVal::literal(colors.text_dim)).with_font_size(FONT_SUB_XS)),
    )?;
    let nav_l = row(grow(), fixed((metrics.settings_nav_item_height_px - 2.0).max(24.0)), pad_lr(8.0, 10.0), AlignItems::Center).with_gap(Px(6.0)).with_overflow(clip);
    let nav_item = interactive(
        setup, nav_l,
        super::spec::paint_box(Color::TRANSPARENT, colors.text_body, font_px).with_corner_radii(Corners::all(Px(0.0))),
        hover_active(ov_bg_fg(colors.list_hover, colors.text_body), Some(ov_bg_fg(colors.active_surface, colors.text_body))),
        CursorIcon::Pointer, Some(TransitionSpec::fast()),
    )?;
    let nav_item_active = interactive(
        setup, nav_l,
        super::spec::paint_box(colors.accent_fill, Color::WHITE, font_px).with_corner_radii(Corners::all(Px(0.0))),
        hover_active(ov_bg_fg(colors.accent_hover, Color::WHITE), Some(ov_bg_fg(colors.accent_active, Color::WHITE))),
        CursorIcon::Pointer, Some(TransitionSpec::fast()),
    )?;

    // Switches & segmented group
    let on_hover = kpui::kit::mix(Color::WHITE, colors.switch_on, 0.08);
    let switch_track_off = switch_track(setup, JustifyContent::Start, colors.switch_off, colors.input_border, colors.switch_off, colors.border_hover)?;
    let switch_track_on = switch_track(setup, JustifyContent::End, colors.switch_on, colors.switch_on, on_hover, on_hover)?;
    let switch_knob = card(setup, row(fixed(16.0), fixed(16.0), no_padding(), AlignItems::Center), Color::WHITE, Color::WHITE, FONT_MICRO, Color::WHITE, rad.lg())?;
    let segmented_group = card(
        setup,
        row(Sizing::FitContent, Sizing::FitContent, Edges::all(MICRO_GAP), AlignItems::Center).with_gap(sp.s4()).with_overflow(clip),
        colors.input_bg, colors.text_body, font_px, colors.input_border, rad.lg(),
    )?;

    Ok(SettingsStyles {
        dialog: shell.dialog, right_pane: shell.right_pane, body: shell.body,
        pane_divider: shell.pane_divider, breadcrumb: shell.breadcrumb,
        breadcrumb_left: shell.breadcrumb_left, breadcrumb_page: shell.breadcrumb_page,
        history_btn: shell.history_btn, titlebar: shell.titlebar, title_group: shell.title_group,
        title_text: shell.title_text, title_close: shell.title_close,
        scroll_content: shell.scroll_content, scroll_track: shell.scroll_track,
        scroll_thumb: shell.scroll_thumb, sidebar_tree_viewport: shell.sidebar_tree_viewport,
        scroll_row: shell.scroll_row, keymap_row: btns.keymap_row,
        provenance_badge: btns.provenance_badge,
        provenance_badge_override: btns.provenance_badge_override,
        title_badge_group: btns.title_badge_group,
        segment_btn: btns.segment, segment_btn_active: btns.segment_active,
        action_btn: btns.action, action_btn_primary: btns.action_primary,
        action_btn_disabled: btns.action_disabled, footer_link: btns.footer_link,
        footer_primary: btns.footer_primary, footer_secondary: btns.footer_secondary,
        footer_secondary_disabled: btns.footer_secondary_disabled, footer: shell.footer,
        header, header_group, header_title, header_btn, sidebar, search_box, search_box_active,
        group_label, nav_item, nav_item_active,
        main_col: body.main_col, section_card: body.section_card,
        setting_row: body.setting_row, setting_row_highlighted: body.setting_row_highlighted,
        setting_text_col: body.setting_text_col, setting_desc: body.setting_desc,
        grid_col: body.grid_col, grid_row: body.grid_row, control_col: body.control_col,
        compact_btn: body.compact_btn, compact_btn_active: body.compact_btn_active,
        switch_track_off, switch_track_on, switch_knob, segmented_group,
        quota_row: body.quota_row, dropdown, stepper, form, plugins,
    })
}

/// Builds one pill switch track with hover feedback and a 150ms color transition.
fn switch_track(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    justify: JustifyContent,
    bg: Color,
    border: Color,
    hover_bg: Color,
    hover_border: Color,
) -> Result<StyleId, RegisterError> {
    interactive(
        setup,
        row(fixed(36.0), fixed(20.0), Edges::all(TIGHT_GAP), AlignItems::Center).with_justify_content(justify),
        paint_card(bg, Color::WHITE, border, Edges::all(Px(1.0)), PANEL_INSET, FONT_MICRO),
        VariantSet::new().with_rule(StateMask::HOVER, super::spec::ov_bg_border(hover_bg, hover_border)),
        CursorIcon::Pointer,
        Some(TransitionSpec::normal()),
    )
}
