// @author kongweiguang
#![deny(unsafe_code)]

//! Token-backed `ChromeStyles` and `EditorFontTier` tables for live plugin `.jsonc` themes.
//!
//! Built-in presets stay literal-backed for zero regression. When a plugin theme is active,
//! `ThemeStyleSets` returns these `ColorVal::token(...)` styles so every surface, border,
//! text role, accent, selection, statusbar, and syntax color resolves LIVE from the active
//! `AppRuntime::palette` without restarting or rebuilding `StyleTable`.

mod overlay;
#[cfg(test)]
mod tests;

use kpui::kernel::RegisterError;
use kpui::kit::ThemeColor;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, ThemeTokenId, ValueState,
};
use kpui::style::{AlignItems, FontStyle, JustifyContent, Overflow, OverflowAxes};
use kpui::types::{Color, Corners, FontFeatures, FontWeight};

use super::tokens;
use super::{
    ChromeStyles, EDITOR_FONT_TIER_COUNT, EditorFontTier, MAX_EDITOR_FONT_PX, MIN_EDITOR_FONT_PX,
    column, fixed, grow_min_zero, intern, no_padding, row, text,
};
use crate::workbench_app::geometry::RADIUS_PANEL;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::KodeThemeSlots;

/// Pre-registered token-backed overrides layered onto a built-in base `ChromeStyles`.
#[derive(Clone, Debug)]
pub(crate) struct DynamicPluginStyles {
    overlay: TokenOverlay,
    editor_tiers: [EditorFontTier; EDITOR_FONT_TIER_COUNT],
}

#[derive(Clone, Copy, Debug)]
struct TokenOverlay {
    // Frame & titlebar
    pub(super) root_stack: StyleId,
    pub(super) root: StyleId,
    pub(super) workbench: StyleId,
    pub(super) topbar: StyleId,
    pub(super) body: StyleId,
    pub(super) stripe: StyleId,
    pub(super) stripe_button_active: StyleId,
    // Docks & sidebar & panel
    pub(super) dock_left: StyleId,
    pub(super) dock_right: StyleId,
    pub(super) dock_bottom: StyleId,
    pub(super) dock_full: StyleId,
    pub(super) dock_header: StyleId,
    pub(super) dock_body: StyleId,
    pub(super) dock_tool_tab_active: StyleId,
    pub(super) dock_tree_row_selected: StyleId,
    pub(super) dock_explorer_row_selected: StyleId,
    // Editor
    pub(super) editor_area: StyleId,
    pub(super) editor_card: StyleId,
    pub(super) editor_surface: StyleId,
    pub(super) editor_lines_col: StyleId,
    pub(super) editor_row: StyleId,
    pub(super) editor_row_active: StyleId,
    pub(super) editor_tabbar: StyleId,
    pub(super) editor_tab_active: StyleId,
    pub(super) editor_tab_active_inactive: StyleId,
    pub(super) editor_tab_accent: StyleId,
    pub(super) editor_selection_bg: StyleId,
    pub(super) editor_selection_inactive_bg: StyleId,
    pub(super) editor_caret: StyleId,
    // Controls & menus
    pub(super) menu: StyleId,
    pub(super) menu_item: StyleId,
    pub(super) menu_item_active: StyleId,
    pub(super) menu_separator: StyleId,
    pub(super) button_primary_tiers: [StyleId; 6],
    pub(super) button_tiers: [StyleId; 6],
    pub(super) button_secondary: StyleId,
    // Statusbar
    pub(super) status_bar: StyleId,
    pub(super) status_body: StyleId,
    pub(super) status_muted: StyleId,
    pub(super) status_dim: StyleId,
    pub(super) status_tnum: StyleId,
    pub(super) status_tnum_error: StyleId,
    pub(super) status_tnum_warn: StyleId,
    pub(super) status_tnum_accent: StyleId,
    // Text & syntax
    pub(super) text_body: StyleId,
    pub(super) text_muted: StyleId,
    pub(super) text_dim: StyleId,
    pub(super) text_accent: StyleId,
    pub(super) text_error: StyleId,
    pub(super) text_warn: StyleId,
    pub(super) text_git_a: StyleId,
    pub(super) text_git_m: StyleId,
    pub(super) text_git_d: StyleId,
    pub(super) text_heading: StyleId,
    pub(super) text_title: StyleId,
    pub(super) syntax: text::SyntaxStyles,
}

impl DynamicPluginStyles {
    /// Registers every token-backed plugin theme style once during `Application::register`.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        font_size: Px,
    ) -> Result<Self, RegisterError> {
        let overlay = overlay::register_overlay(setup, font_size)?;
        let editor_tiers = register_token_editor_tiers(setup)?;
        Ok(Self {
            overlay,
            editor_tiers,
        })
    }

    /// Layers token-backed styles onto `base` so layout stays identical while colors go live.
    pub(crate) fn apply_onto(&self, mut base: ChromeStyles) -> ChromeStyles {
        let o = &self.overlay;
        base.shell.frame.root_stack = o.root_stack;
        base.shell.frame.root = o.root;
        base.shell.frame.workbench = o.workbench;
        base.shell.frame.topbar = o.topbar;
        base.shell.frame.body = o.body;
        base.shell.frame.stripe = o.stripe;
        base.shell.frame.stripe_button_active = o.stripe_button_active;
        base.shell.dock.left = o.dock_left;
        base.shell.dock.right = o.dock_right;
        base.shell.dock.bottom = o.dock_bottom;
        base.shell.dock.full = o.dock_full;
        base.shell.dock.header = o.dock_header;
        base.shell.dock.body = o.dock_body;
        base.shell.dock.tool_tab_active = o.dock_tool_tab_active;
        base.shell.dock.tree_row_selected = o.dock_tree_row_selected;
        base.shell.dock.explorer_row_selected = o.dock_explorer_row_selected;
        base.shell.editor.area = o.editor_area;
        base.shell.editor.card = o.editor_card;
        base.shell.editor.surface = o.editor_surface;
        base.shell.editor.lines_col = o.editor_lines_col;
        base.shell.editor.row = o.editor_row;
        base.shell.editor.row_active = o.editor_row_active;
        base.shell.editor.tabbar = o.editor_tabbar;
        base.shell.editor.tab_active = o.editor_tab_active;
        base.shell.editor.tab_active_inactive = o.editor_tab_active_inactive;
        base.shell.editor.tab_accent = o.editor_tab_accent;
        base.shell.editor.selection_bg = o.editor_selection_bg;
        base.shell.editor.caret = o.editor_caret;
        base.editor_highlights.selection_bg = o.editor_selection_bg;
        base.editor_highlights.selection_inactive_bg = o.editor_selection_inactive_bg;
        base.shell.controls.menu = o.menu;
        base.shell.controls.menu_item = o.menu_item;
        base.shell.controls.menu_item_active = o.menu_item_active;
        base.shell.controls.menu_separator = o.menu_separator;
        base.shell.controls.button = o.button_secondary;
        base.shell.controls.button_primary_tiers = o.button_primary_tiers;
        base.shell.controls.button_tiers = o.button_tiers;
        base.statusbar.bar = o.status_bar;
        base.statusbar.text_body = o.status_body;
        base.statusbar.text_muted = o.status_muted;
        base.statusbar.text_dim = o.status_dim;
        base.statusbar.text_tnum = o.status_tnum;
        base.statusbar.text_tnum_error = o.status_tnum_error;
        base.statusbar.text_tnum_warn = o.status_tnum_warn;
        base.statusbar.text_tnum_accent = o.status_tnum_accent;
        base.text.body = o.text_body;
        base.text.muted = o.text_muted;
        base.text.dim = o.text_dim;
        base.text.accent = o.text_accent;
        base.text.error = o.text_error;
        base.text.warn = o.text_warn;
        base.text.git_a = o.text_git_a;
        base.text.git_m = o.text_git_m;
        base.text.git_d = o.text_git_d;
        base.text.heading = o.text_heading;
        base.text.title = o.text_title;
        base.syntax = o.syntax;
        base
    }

    /// Returns the token-backed editor font tier matching `font_size` (`10..=24` px).
    pub(crate) fn editor_font_tier(&self, font_size: u8) -> &EditorFontTier {
        let clamped = font_size.clamp(MIN_EDITOR_FONT_PX, MAX_EDITOR_FONT_PX);
        &self.editor_tiers[(clamped - MIN_EDITOR_FONT_PX) as usize]
    }
}

pub(super) fn tok_box(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    bg: ThemeTokenId,
    fg: ThemeTokenId,
    border: Option<(ThemeTokenId, Edges<Px>)>,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    let mut paint = PaintStyle::new()
        .with_background(ColorVal::token(bg))
        .with_foreground(ColorVal::token(fg))
        .with_font_size(font_size);
    if let Some((border_tok, widths)) = border {
        paint = paint
            .with_border_color(ColorVal::token(border_tok))
            .with_border_widths(widths);
    }
    intern(setup, StyleEntry::new().with_layout(layout).with_paint(paint))
}

pub(super) fn tok_editor_surface(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    bg: ColorVal,
    fg: ThemeTokenId,
    font_px: Px,
    cursor: CursorIcon,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new()
            .with_layout(layout)
            .with_paint(
                PaintStyle::new()
                    .with_background(bg)
                    .with_foreground(ColorVal::token(fg))
                    .with_corner_radii(Corners::all(Px(RADIUS_PANEL)))
                    .with_font_size(font_px)
                    .with_font_family(super::super::typography::code_font_family_spec()),
            )
            .with_cursor(cursor),
    )
}

pub(super) fn tok_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: ThemeTokenId,
    font_size: Px,
    weight: FontWeight,
    tnum: bool,
) -> Result<StyleId, RegisterError> {
    let mut paint = PaintStyle::new()
        .with_foreground(ColorVal::token(fg))
        .with_font_size(font_size)
        .with_font_weight(weight);
    if tnum {
        paint = paint.with_font_features(FontFeatures::TNUM);
    }
    intern(setup, StyleEntry::new().with_paint(paint))
}

fn tok_mono(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    fg: ThemeTokenId,
    font_size: Px,
    weight: FontWeight,
    style: FontStyle,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::token(fg))
                .with_font_size(font_size)
                .with_font_family(super::super::typography::code_font_family_spec())
                .with_font_weight(weight)
                .with_font_style(style),
        ),
    )
}

pub(super) fn tok_syntax(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    font_size: Px,
) -> Result<text::SyntaxStyles, RegisterError> {
    let comment = tok_mono(
        setup,
        ThemeColor::SLOT_SYNTAX_COMMENT,
        font_size,
        FontWeight::NORMAL,
        FontStyle::Italic,
    )?;
    let comment_normal = tok_mono(
        setup,
        ThemeColor::SLOT_SYNTAX_COMMENT,
        font_size,
        FontWeight::NORMAL,
        FontStyle::Normal,
    )?;
    let comment_selected = tok_mono(
        setup,
        KodeThemeSlots::SELECTION_FG,
        font_size,
        FontWeight::NORMAL,
        FontStyle::Italic,
    )?;
    let comment_selected_normal = tok_mono(
        setup,
        KodeThemeSlots::SELECTION_FG,
        font_size,
        FontWeight::NORMAL,
        FontStyle::Normal,
    )?;
    Ok(text::SyntaxStyles {
        body: tok_mono(setup, ThemeColor::SLOT_TEXT, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
        comment,
        comment_normal,
        comment_selected,
        comment_selected_normal,
        keyword: tok_mono(setup, ThemeColor::SLOT_SYNTAX_KEYWORD, font_size, FontWeight::BOLD, FontStyle::Normal)?,
        type_: tok_mono(setup, ThemeColor::SLOT_SYNTAX_TYPE, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
        function: tok_mono(setup, ThemeColor::SLOT_SYNTAX_FN, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
        string: tok_mono(setup, ThemeColor::SLOT_SYNTAX_STRING, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
        number: tok_mono(setup, ThemeColor::SLOT_SYNTAX_NUMBER, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
        attribute: tok_mono(setup, ThemeColor::SLOT_TEXT, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
        tag: tok_mono(setup, ThemeColor::SLOT_SYNTAX_ATTR, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
        markdown_code: tok_mono(setup, ThemeColor::SLOT_SYNTAX_STRING, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
        markdown_link: tok_mono(setup, ThemeColor::SLOT_ACCENT, font_size, FontWeight::NORMAL, FontStyle::Normal)?,
    })
}

fn register_token_editor_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<[EditorFontTier; EDITOR_FONT_TIER_COUNT], RegisterError> {
    let sp = tokens::spacing();
    let hidden = OverflowAxes::all(Overflow::Hidden);
    let mut tiers = Vec::with_capacity(EDITOR_FONT_TIER_COUNT);
    for size in MIN_EDITOR_FONT_PX..=MAX_EDITOR_FONT_PX {
        let px = Px(f32::from(size));
        let row_h = f32::from(crate::workbench_app::shell_state::code_font_line_height_px(size));
        tiers.push(EditorFontTier {
            row_height_px: row_h,
            syntax: tok_syntax(setup, px)?,
            gutter_dim: tok_mono(setup, KodeThemeSlots::GUTTER_IDLE, px, FontWeight::NORMAL, FontStyle::Normal)?,
            gutter_active: tok_mono(setup, KodeThemeSlots::GUTTER_CUR, px, FontWeight::NORMAL, FontStyle::Normal)?,
            row: tok_editor_surface(setup, row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(hidden), ColorVal::literal(Color::TRANSPARENT), ThemeColor::SLOT_TEXT, px, CursorIcon::Default)?,
            row_active: tok_editor_surface(setup, row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(hidden), ColorVal::token(KodeThemeSlots::CARET_ROW), ThemeColor::SLOT_TEXT, px, CursorIcon::Default)?,
            gutter: tok_editor_surface(setup, row(fixed(54.0), fixed(row_h), Edges::new(Px(0.0), sp.s4(), Px(0.0), Px(0.0)), AlignItems::Center).with_gap(sp.s6()).with_justify_content(JustifyContent::End), ColorVal::literal(Color::TRANSPARENT), KodeThemeSlots::GUTTER_IDLE, px, CursorIcon::Default)?,
            code_layer: tok_editor_surface(setup, row(grow_min_zero(), fixed(row_h), Edges::new(Px(0.0), Px(0.0), Px(0.0), sp.s6()), AlignItems::Center).with_overflow(hidden), ColorVal::literal(Color::TRANSPARENT), ThemeColor::SLOT_TEXT, px, CursorIcon::Text)?,
            code_layer_link: tok_editor_surface(setup, row(grow_min_zero(), fixed(row_h), Edges::new(Px(0.0), Px(0.0), Px(0.0), sp.s6()), AlignItems::Center).with_overflow(hidden), ColorVal::literal(Color::TRANSPARENT), ThemeColor::SLOT_TEXT, px, CursorIcon::Pointer)?,
            fold_slot: intern(setup, StyleEntry::new().with_layout(row(fixed(16.0), fixed(row_h), no_padding(), AlignItems::Center).with_justify_content(JustifyContent::Center)).with_paint(PaintStyle::new().with_foreground(ColorVal::token(KodeThemeSlots::GUTTER_IDLE)).with_font_size(tokens::font_scale().sm())))?,
            caret: intern(setup, StyleEntry::new().with_layout(column(fixed(2.0), fixed((row_h - 2.0).max(12.0)), no_padding(), AlignItems::Stretch)).with_paint(PaintStyle::new().with_background(ColorVal::token(ThemeColor::SLOT_CARET)).with_foreground(ColorVal::token(ThemeColor::SLOT_CARET)).with_font_size(px)))?,
            sticky_root: tok_box(setup, column(grow_min_zero(), Sizing::FitContent, Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)), AlignItems::Stretch).with_overflow(hidden), KodeThemeSlots::EDITOR_BG, ThemeColor::SLOT_TEXT, Some((ThemeColor::SLOT_DIVIDER, Edges::new(Px(0.0), Px(0.0), Px(1.0), Px(0.0)))), px)?,
            sticky_row: intern(setup, StyleEntry::new().with_layout(row(grow_min_zero(), fixed(row_h), no_padding(), AlignItems::Center).with_overflow(hidden)).with_paint(PaintStyle::new().with_background(ColorVal::literal(Color::TRANSPARENT)).with_foreground(ColorVal::token(ThemeColor::SLOT_TEXT)).with_font_size(px)).with_variants(kpui::style::VariantSet::new().with_rule(kpui::prelude::StateMask::HOVER, kpui::style::PaintOverride::new().with_background(ColorVal::token(KodeThemeSlots::LIST_HOVER)))).with_cursor(CursorIcon::Pointer).with_transition(kpui::style::TransitionSpec::fast()))?,
            sticky_gutter: tok_editor_surface(setup, row(fixed(54.0), fixed(row_h), Edges::new(Px(0.0), sp.s4(), Px(0.0), Px(0.0)), AlignItems::Center).with_gap(sp.s6()).with_justify_content(JustifyContent::End), ColorVal::literal(Color::TRANSPARENT), KodeThemeSlots::GUTTER_IDLE, px, CursorIcon::Pointer)?,
            sticky_code_layer: tok_editor_surface(setup, row(grow_min_zero(), fixed(row_h), Edges::new(Px(0.0), Px(0.0), Px(0.0), sp.s6()), AlignItems::Center).with_overflow(hidden), ColorVal::literal(Color::TRANSPARENT), ThemeColor::SLOT_TEXT, px, CursorIcon::Pointer)?,
        });
    }
    tiers.try_into().map_err(|_| RegisterError::RegistryFull)
}
