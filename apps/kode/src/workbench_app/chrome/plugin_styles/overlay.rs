// @author kongweiguang
#![deny(unsafe_code)]

//! Surface, chrome, menu, button, and statusbar token style registration for plugin themes.
//!
//! Layout geometry mirrors the built-in literal style builders (sharing the exact tab bar,
//! tab, and underline layout helpers) so switching to a custom plugin palette never shifts
//! widget dimensions or flex directions.

use kpui::kernel::RegisterError;
use kpui::kit::ThemeColor;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintOverride, PaintStyle, Px,
    Sizing, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, Elevation, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, FontFeatures, FontWeight, StateMask};

use super::super::layout::{tab_layout, tab_underline_layout, tabbar_layout};
use super::super::tokens::{
    self, BUTTON_WIDTH_TIERS, CONTROL_GAP, FONT_STATUS, FONT_TITLE, PANEL_INSET,
};
use super::super::{column, fixed, grow, grow_min_zero, intern, no_padding, padding, row};
use super::{TokenOverlay, tok_box, tok_editor_surface, tok_syntax, tok_text};
use crate::workbench_app::emit::statusbar::types::{STATUS_HEIGHT_PX, STATUS_PAD_X_PX};
use crate::workbench_app::geometry::{
    PANEL_GAP, PANEL_HEADER_H, RADIUS_ROW, STRIPE_BTN, STRIPE_W, TOP_BAR, TREE_ROW,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::KodeThemeSlots;

#[allow(clippy::too_many_lines, reason = "Flat token style table matching built-in layout")]
pub(super) fn register_overlay(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    font_size: Px,
) -> Result<TokenOverlay, RegisterError> {
    let sp = tokens::spacing();
    let fs = tokens::font_scale();
    let rad = tokens::radii();
    let clip = OverflowAxes::all(Overflow::Clip);
    let hidden = OverflowAxes::all(Overflow::Hidden);
    let row_h = crate::theme::metrics::code_line_height_px(tokens::CODE_FONT);
    let div = ThemeColor::SLOT_DIVIDER;

    let root_stack = tok_box(
        setup,
        LayoutStyle::new().with_display(DisplayMode::Stack).with_width(grow_min_zero()).with_height(grow_min_zero()).with_overflow(clip),
        ThemeColor::SLOT_FRAME, ThemeColor::SLOT_TEXT, None, fs.base(),
    )?;
    let root = tok_box(
        setup,
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip),
        ThemeColor::SLOT_FRAME, ThemeColor::SLOT_TEXT, None, fs.base(),
    )?;
    let workbench = tok_box(
        setup,
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
        ThemeColor::SLOT_FRAME, ThemeColor::SLOT_TEXT, None, fs.base(),
    )?;
    let topbar = tok_box(
        setup,
        row(grow_min_zero(), fixed(TOP_BAR), Edges::all(Px(0.0)), AlignItems::Center).with_gap(sp.s6()),
        KodeThemeSlots::TITLEBAR_BG, ThemeColor::SLOT_TEXT,
        Some((div, Edges::new(Px(0.0), Px(0.0), tokens::DIVIDER_PX, Px(0.0)))), fs.base(),
    )?;
    let body = tok_box(
        setup,
        row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
        ThemeColor::SLOT_FRAME, ThemeColor::SLOT_TEXT, None, fs.base(),
    )?;
    let stripe = tok_box(
        setup,
        column(fixed(STRIPE_W), grow(), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::SpaceBetween),
        KodeThemeSlots::SIDEBAR_BG, ThemeColor::SLOT_MUTED,
        Some((div, Edges::new(Px(0.0), tokens::DIVIDER_PX, Px(0.0), Px(0.0)))), fs.base(),
    )?;
    let stripe_button_active = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(fixed(STRIPE_BTN), fixed(STRIPE_BTN), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::token(KodeThemeSlots::STRIPE_ACTIVE_BG))
                    .with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT))
                    .with_border_color(ColorVal::literal(Color::TRANSPARENT))
                    .with_border_widths(Edges::all(Px(0.0)))
                    .with_corner_radii(Corners::all(Px(RADIUS_ROW)))
                    .with_font_size(fs.base()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(StateMask::HOVER, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::STRIPE_ACTIVE_HOVER)))
                    .with_rule(StateMask::FOCUS_VISIBLE, PaintOverride::new().with_border_color(ColorVal::token(ThemeColor::SLOT_ACCENT)).with_border_widths(Edges::all(Px(1.0)))),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )?;
    let dock_left = tok_box(
        setup,
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
        KodeThemeSlots::SIDEBAR_BG, ThemeColor::SLOT_TEXT,
        Some((div, Edges::new(Px(0.0), tokens::DIVIDER_PX, Px(0.0), Px(0.0)))), fs.base(),
    )?;
    let dock_right = tok_box(
        setup,
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch),
        KodeThemeSlots::SIDEBAR_BG, ThemeColor::SLOT_TEXT,
        Some((div, Edges::new(Px(0.0), Px(0.0), Px(0.0), tokens::DIVIDER_PX))), fs.base(),
    )?;
    let dock_bottom = tok_box(
        setup,
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip),
        KodeThemeSlots::PANEL_BG, ThemeColor::SLOT_TEXT,
        Some((div, Edges::new(tokens::DIVIDER_PX, Px(0.0), Px(0.0), Px(0.0)))), fs.base(),
    )?;
    let dock_full = tok_box(
        setup,
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip),
        KodeThemeSlots::PANEL_BG, ThemeColor::SLOT_TEXT, None, fs.base(),
    )?;
    let dock_header = tok_box(
        setup,
        row(grow_min_zero(), fixed(PANEL_HEADER_H), Edges::new(Px(0.0), sp.s8(), Px(0.0), sp.s12()), AlignItems::Center)
            .with_justify_content(JustifyContent::SpaceBetween).with_gap(sp.s6()).with_overflow(clip),
        KodeThemeSlots::SIDEBAR_BG, ThemeColor::SLOT_TEXT, None, fs.sm(),
    )?;
    let dock_body = intern(
        setup,
        StyleEntry::new()
            .with_layout(column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(clip))
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)).with_font_size(fs.base())),
    )?;
    let dock_tool_tab_active = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(Sizing::FitContent, fixed(tokens::DOCK_TAB_HEIGHT), Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(10.0)), AlignItems::Center).with_overflow(clip))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT))
                    .with_border_color(ColorVal::token(ThemeColor::SLOT_ACCENT))
                    .with_border_widths(Edges::new(Px(0.0), Px(0.0), Px(tokens::TAB_UNDERLINE), Px(0.0)))
                    .with_font_size(FONT_STATUS),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(StateMask::HOVER, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::LIST_HOVER)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)))
                    .with_rule(StateMask::ACTIVE, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::ACTIVE_SURFACE)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT))),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )?;
    let row_pill_layout = row(grow(), fixed(TREE_ROW), Edges::new(Px(0.0), sp.s6(), Px(0.0), sp.s6()), AlignItems::Center).with_gap(CONTROL_GAP);
    let dock_tree_row_selected = intern(
        setup,
        StyleEntry::new()
            .with_layout(row_pill_layout)
            .with_paint(PaintStyle::new().with_background(ColorVal::token(KodeThemeSlots::LIST_SELECTED_FOCUSED)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)).with_corner_radii(Corners::all(Px(tokens::RADIUS_LIST_ROW))).with_font_size(fs.base()))
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )?;
    let dock_explorer_row_selected = intern(
        setup,
        StyleEntry::new()
            .with_layout(row_pill_layout)
            .with_paint(PaintStyle::new().with_background(ColorVal::token(KodeThemeSlots::LIST_SELECTED_FOCUSED)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)).with_corner_radii(Corners::all(Px(tokens::RADIUS_LIST_ROW))).with_font_size(fs.base()))
            .with_cursor(CursorIcon::Pointer),
    )?;
    let editor_area = tok_box(
        setup,
        row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_gap(Px(PANEL_GAP)),
        ThemeColor::SLOT_FRAME, ThemeColor::SLOT_TEXT, None, fs.base(),
    )?;
    let editor_card = tok_box(
        setup,
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(hidden),
        KodeThemeSlots::EDITOR_BG, ThemeColor::SLOT_TEXT, None, fs.base(),
    )?;
    let editor_surface = tok_editor_surface(
        setup,
        row(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch).with_overflow(hidden),
        ColorVal::token(KodeThemeSlots::EDITOR_BG), ThemeColor::SLOT_TEXT, Px(tokens::CODE_FONT), CursorIcon::Default,
    )?;
    let editor_lines_col = tok_editor_surface(
        setup,
        column(grow_min_zero(), grow_min_zero(), Edges::new(sp.s4(), Px(0.0), sp.s4(), Px(0.0)), AlignItems::Stretch).with_overflow(hidden),
        ColorVal::token(KodeThemeSlots::EDITOR_BG), ThemeColor::SLOT_TEXT, Px(tokens::CODE_FONT), CursorIcon::Default,
    )?;
    let editor_row = tok_editor_surface(
        setup,
        row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(hidden),
        ColorVal::literal(Color::TRANSPARENT), ThemeColor::SLOT_TEXT, font_size, CursorIcon::Default,
    )?;
    let editor_row_active = tok_editor_surface(
        setup,
        row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(hidden),
        ColorVal::token(KodeThemeSlots::CARET_ROW), ThemeColor::SLOT_TEXT, font_size, CursorIcon::Default,
    )?;
    // Tab bar shell, active/inactive tabs, and 3px bottom underline reuse the exact built-in layouts.
    let editor_tabbar = tok_box(
        setup,
        tabbar_layout(),
        KodeThemeSlots::SIDEBAR_BG, ThemeColor::SLOT_TEXT,
        Some((div, Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)))), FONT_TITLE,
    )?;
    let editor_tab_active = intern(
        setup,
        StyleEntry::new()
            .with_layout(tab_layout())
            .with_paint(PaintStyle::new().with_background(ColorVal::token(KodeThemeSlots::EDITOR_BG)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)).with_font_size(FONT_TITLE))
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )?;
    let editor_tab_active_inactive = intern(
        setup,
        StyleEntry::new()
            .with_layout(tab_layout())
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)).with_foreground(ColorVal::token(ThemeColor::SLOT_MUTED)).with_font_size(FONT_TITLE))
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )?;
    let editor_tab_accent = tok_box(
        setup,
        tab_underline_layout(),
        KodeThemeSlots::TAB_UNDERLINE, KodeThemeSlots::TAB_UNDERLINE, None, fs.sm(),
    )?;
    let editor_selection_bg = intern(
        setup,
        StyleEntry::new()
            .with_layout(row(Sizing::FitContent, fixed(row_h), no_padding(), AlignItems::Center))
            .with_paint(PaintStyle::new().with_background(ColorVal::token(KodeThemeSlots::EDITOR_SELECTION_BG)).with_foreground(ColorVal::token(KodeThemeSlots::SELECTION_FG)).with_font_size(fs.md())),
    )?;
    let editor_selection_inactive_bg = intern(
        setup,
        StyleEntry::new().with_paint(PaintStyle::new().with_background(ColorVal::token(KodeThemeSlots::EDITOR_SELECTION_INACTIVE_BG))),
    )?;
    let editor_caret = tok_box(
        setup,
        column(fixed(2.0), fixed((row_h - 2.0).max(12.0)), no_padding(), AlignItems::Stretch),
        ThemeColor::SLOT_CARET, ThemeColor::SLOT_CARET, None, fs.md(),
    )?;
    let menu = intern(
        setup,
        StyleEntry::new()
            .with_layout(column(Sizing::MinMax { min: tokens::MENU_MIN_W, max: tokens::MENU_MAX_W }, Sizing::FitContent, padding(sp.s6().0), AlignItems::Stretch).with_gap(tokens::TIGHT_GAP))
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::token(ThemeColor::SLOT_POPUP))
                    .with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT))
                    .with_border_color(ColorVal::token(ThemeColor::SLOT_BORDER))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(rad.lg()))
                    .with_font_size(fs.sm())
                    .with_elevation(Elevation::Medium),
            ),
    )?;
    let menu_item_layout = row(grow(), fixed(28.0), Edges::new(Px(0.0), PANEL_INSET, Px(0.0), PANEL_INSET), AlignItems::Center).with_gap(sp.s8());
    let menu_item = intern(
        setup,
        StyleEntry::new()
            .with_layout(menu_item_layout)
            .with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)).with_corner_radii(Corners::all(rad.md())).with_font_size(fs.sm()))
            .with_variants(
                VariantSet::new()
                    .with_rule(StateMask::HOVER, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::LIST_HOVER)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)))
                    .with_rule(StateMask::ACTIVE, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::ACCENT_SOFT)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)))
                    .with_rule(StateMask::DISABLED, PaintOverride::new().with_opacity(0.45)),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )?;
    let menu_item_active = intern(
        setup,
        StyleEntry::new()
            .with_layout(menu_item_layout)
            .with_paint(PaintStyle::new().with_background(ColorVal::token(ThemeColor::SLOT_ACCENT_FILL)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT_ON_ACCENT)).with_corner_radii(Corners::all(rad.md())).with_font_size(fs.sm()))
            .with_variants(
                VariantSet::new()
                    .with_rule(StateMask::HOVER, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::ACCENT_HOVER)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT_ON_ACCENT)))
                    .with_rule(StateMask::ACTIVE, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::ACCENT_ACTIVE)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT_ON_ACCENT))),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::micro()),
    )?;
    let menu_separator = tok_box(
        setup,
        row(grow_min_zero(), fixed(1.0), no_padding(), AlignItems::Center),
        div, ThemeColor::SLOT_TEXT, None, fs.sm(),
    )?;
    let button_secondary = register_secondary_pill(setup, row(Sizing::FitContent, fixed(27.0), Edges::new(Px(0.0), sp.s16(), Px(0.0), sp.s12()), AlignItems::Center))?;
    let (button_tiers, button_primary_tiers) = register_button_tiers(setup)?;
    let status_bar = intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::Percent(1.0)).with_height(fixed(STATUS_HEIGHT_PX))
                    .with_padding(Edges::new(Px(0.0), Px(STATUS_PAD_X_PX), Px(0.0), Px(STATUS_PAD_X_PX)))
                    .with_align_items(AlignItems::Center).with_justify_content(JustifyContent::SpaceBetween),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::token(KodeThemeSlots::STATUSBAR_BG))
                    .with_foreground(ColorVal::token(ThemeColor::SLOT_MUTED))
                    .with_border_color(ColorVal::token(div))
                    .with_border_widths(Edges::new(Px(1.0), Px(0.0), Px(0.0), Px(0.0)))
                    .with_font_size(Px(tokens::META_FONT))
                    .with_font_features(FontFeatures::TNUM),
            ),
    )?;
    let meta = Px(tokens::META_FONT);
    Ok(TokenOverlay {
        root_stack, root, workbench, topbar, body, stripe, stripe_button_active,
        dock_left, dock_right, dock_bottom, dock_full, dock_header, dock_body,
        dock_tool_tab_active, dock_tree_row_selected, dock_explorer_row_selected,
        editor_area, editor_card, editor_surface, editor_lines_col, editor_row,
        editor_row_active, editor_tabbar, editor_tab_active, editor_tab_active_inactive,
        editor_tab_accent, editor_selection_bg, editor_selection_inactive_bg, editor_caret,
        menu, menu_item, menu_item_active, menu_separator, button_primary_tiers,
        button_tiers, button_secondary, status_bar,
        status_body: tok_text(setup, ThemeColor::SLOT_TEXT, meta, FontWeight::NORMAL, false)?,
        status_muted: tok_text(setup, ThemeColor::SLOT_MUTED, meta, FontWeight::NORMAL, false)?,
        status_dim: tok_text(setup, ThemeColor::SLOT_DIM, meta, FontWeight::NORMAL, false)?,
        status_tnum: tok_text(setup, ThemeColor::SLOT_MUTED, meta, FontWeight::NORMAL, true)?,
        status_tnum_error: tok_text(setup, ThemeColor::SLOT_ERROR, meta, FontWeight::NORMAL, true)?,
        status_tnum_warn: tok_text(setup, ThemeColor::SLOT_WARNING, meta, FontWeight::NORMAL, true)?,
        status_tnum_accent: tok_text(setup, ThemeColor::SLOT_ACCENT, meta, FontWeight::NORMAL, true)?,
        text_body: tok_text(setup, ThemeColor::SLOT_TEXT, fs.base(), FontWeight::NORMAL, false)?,
        text_muted: tok_text(setup, ThemeColor::SLOT_MUTED, fs.sm(), FontWeight::NORMAL, false)?,
        text_dim: tok_text(setup, ThemeColor::SLOT_DIM, fs.sm(), FontWeight::NORMAL, false)?,
        text_accent: tok_text(setup, ThemeColor::SLOT_ACCENT, fs.sm(), FontWeight::NORMAL, false)?,
        text_error: tok_text(setup, ThemeColor::SLOT_ERROR, fs.sm(), FontWeight::NORMAL, false)?,
        text_warn: tok_text(setup, ThemeColor::SLOT_WARNING, fs.sm(), FontWeight::NORMAL, false)?,
        text_git_a: tok_text(setup, ThemeColor::SLOT_STATUS_ADDED, fs.sm(), FontWeight::NORMAL, false)?,
        text_git_m: tok_text(setup, ThemeColor::SLOT_STATUS_MODIFIED, fs.sm(), FontWeight::NORMAL, false)?,
        text_git_d: tok_text(setup, ThemeColor::SLOT_STATUS_DELETED, fs.sm(), FontWeight::NORMAL, false)?,
        text_heading: tok_text(setup, ThemeColor::SLOT_TEXT, fs.xl(), FontWeight::BOLD, false)?,
        text_title: tok_text(setup, ThemeColor::SLOT_TEXT, FONT_TITLE, FontWeight::NORMAL, false)?,
        syntax: tok_syntax(setup, font_size)?,
    })
}

fn register_button_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<([StyleId; 6], [StyleId; 6]), RegisterError> {
    let sp = tokens::spacing();
    let mut secondary = [StyleId::DEFAULT; 6];
    let mut primary = [StyleId::DEFAULT; 6];
    for (index, width) in BUTTON_WIDTH_TIERS.iter().enumerate() {
        let layout = row(fixed(*width), fixed(27.0), Edges::new(Px(0.0), sp.s12(), Px(0.0), sp.s12()), AlignItems::Center).with_justify_content(JustifyContent::Center);
        secondary[index] = register_secondary_pill(setup, layout)?;
        primary[index] = register_primary_pill(setup, layout)?;
    }
    Ok((secondary, primary))
}

fn register_secondary_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(Color::TRANSPARENT))
                    .with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT))
                    .with_border_color(ColorVal::token(ThemeColor::SLOT_BORDER))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(tokens::radii().md()))
                    .with_font_size(tokens::font_scale().sm()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(StateMask::HOVER, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::LIST_HOVER)).with_border_color(ColorVal::token(ThemeColor::SLOT_BORDER)))
                    .with_rule(StateMask::ACTIVE, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::ACTIVE_SURFACE)).with_border_color(ColorVal::token(ThemeColor::SLOT_BORDER))),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}

fn register_primary_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::token(ThemeColor::SLOT_ACCENT_FILL))
                    .with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT_ON_ACCENT))
                    .with_border_color(ColorVal::token(ThemeColor::SLOT_ACCENT_FILL))
                    .with_border_widths(Edges::all(Px(1.0)))
                    .with_corner_radii(Corners::all(tokens::radii().md()))
                    .with_font_size(tokens::font_scale().sm()),
            )
            .with_variants(
                VariantSet::new()
                    .with_rule(StateMask::HOVER, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::ACCENT_HOVER)).with_border_color(ColorVal::token(KodeThemeSlots::ACCENT_HOVER)))
                    .with_rule(StateMask::ACTIVE, PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::ACCENT_ACTIVE)).with_border_color(ColorVal::token(KodeThemeSlots::ACCENT_ACTIVE))),
            )
            .with_cursor(CursorIcon::Pointer)
            .with_transition(TransitionSpec::fast()),
    )
}
