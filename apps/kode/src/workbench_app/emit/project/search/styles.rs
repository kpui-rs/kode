// @author kongweiguang
#![deny(unsafe_code)]

//! Pre-registered style tokens for compact search option chips, count badges, and match highlights.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintOverride, PaintStyle, Px,
    Sizing, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes, TextOverflow};
use kpui::types::{Color, Corners, StateMask, WhiteSpace};

use crate::workbench_app::chrome::ChromeStyles;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

pub(crate) use crate::workbench_app::chrome::tokens::{
    SEARCH_CHIP_HEIGHT_PX, SEARCH_CHIP_WIDTH_PX,
};

/// Style bundle driving compact search controls, group badges, and exact match overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SearchPanelStyles {
    pub(crate) chip_idle: StyleId,
    pub(crate) chip_active: StyleId,
    pub(crate) chip_wide_idle: StyleId,
    pub(crate) chip_wide_active: StyleId,
    pub(crate) count_badge: StyleId,
    pub(crate) match_highlight_bg: StyleId,
    pub(crate) line_number_col: StyleId,
    pub(crate) dimmed_results: StyleId,
    pub(crate) find_result_row: StyleId,
    pub(crate) find_result_row_selected: StyleId,
    pub(crate) find_result_loc: StyleId,
    pub(crate) find_result_snippet: StyleId,
}

impl SearchPanelStyles {
    /// Registers dedicated `24x22px` chip, badge, and match highlight styles for one theme.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let chip_idle = register_chip_style(setup, colors, SEARCH_CHIP_WIDTH_PX, false)?;
        let chip_active = register_chip_style(setup, colors, SEARCH_CHIP_WIDTH_PX, true)?;
        let chip_wide_idle = register_chip_style(setup, colors, 28.0, false)?;
        let chip_wide_active = register_chip_style(setup, colors, 28.0, true)?;
        let count_badge = register_count_badge(setup, colors)?;
        let match_highlight_bg = intern(
            setup,
            StyleEntry::new().with_paint(
                PaintStyle::new().with_background(ColorVal::literal(
                    kpui::kit::with_alpha(colors.warn, 118.0 / 255.0),
                )),
            ),
        )?;
        let line_number_col = register_line_number_col(setup, colors)?;
        let find_result_row = register_find_result_row(setup, colors, false)?;
        let find_result_row_selected = register_find_result_row(setup, colors, true)?;
        let find_result_loc = register_find_result_text(setup, colors.text_body, false)?;
        let find_result_snippet = register_find_result_text(setup, colors.text_muted, true)?;
        let dimmed_results = intern(
            setup,
            StyleEntry::new()
                .with_layout(
                    LayoutStyle::new()
                        .with_display(DisplayMode::FlexCol)
                        .with_width(Sizing::Percent(1.0))
                        .with_height(Sizing::Grow {
                            weight: 1.0,
                            min: Some(Px(0.0)),
                            max: None,
                        })
                        .with_overflow(OverflowAxes::all(Overflow::Clip)),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_opacity(crate::search_panel::view_state::SEARCH_DIM_OPACITY),
                ),
        )?;
        Ok(Self {
            chip_idle,
            chip_active,
            chip_wide_idle,
            chip_wide_active,
            count_badge,
            match_highlight_bg,
            line_number_col,
            dimmed_results,
            find_result_row,
            find_result_row_selected,
            find_result_loc,
            find_result_snippet,
        })
    }

    /// Derives compact fallback tokens from already-registered `ChromeStyles`.
    ///
    /// Keeps the grouped search tree and compact `Aa`/`\b`/`.*` chips sharp before the
    /// Integration Owner wires `SearchPanelStyles::register` into `chrome/layout.rs`.
    pub(crate) const fn fallback_from_chrome(styles: &ChromeStyles) -> Self {
        Self {
            chip_idle: styles.shell.controls.header_icon_button,
            chip_active: styles.shell.controls.badge,
            chip_wide_idle: styles.shell.controls.icon_button,
            chip_wide_active: styles.shell.frame.stripe_button_active,
            count_badge: styles.shell.controls.badge,
            match_highlight_bg: styles.editor_highlights.find_active_bg,
            line_number_col: styles.text.dim,
            dimmed_results: styles.shell.dock.body,
            find_result_row: styles.shell.dock.tree_row,
            find_result_row_selected: styles.shell.dock.tree_row_selected,
            find_result_loc: styles.text.body,
            find_result_snippet: styles.text.muted,
        }
    }
}

/// Registers one compact rounded toggle chip style with optional active accent fill.
fn register_chip_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    width_px: f32,
    active: bool,
) -> Result<StyleId, RegisterError> {
    let layout = LayoutStyle::new()
        .with_width(Sizing::Fixed(Px(width_px)))
        .with_height(Sizing::Fixed(Px(SEARCH_CHIP_HEIGHT_PX)))
        .with_padding(Edges::all(Px(0.0)))
        .with_align_items(AlignItems::Center)
        .with_justify_content(JustifyContent::Center);
    let rad = kpui::style::tokens::RadiusScale::default();
    let fs = kpui::style::tokens::FontScale::default();
    let paint = if active {
        PaintStyle::new()
            .with_background(ColorVal::literal(colors.accent_fill))
            .with_foreground(ColorVal::literal(Color::WHITE))
            .with_border_color(ColorVal::literal(colors.accent_fill))
            .with_border_widths(Edges::all(Px(1.0)))
            .with_corner_radii(Corners::all(rad.sm()))
            .with_font_size(fs.xs())
    } else {
        PaintStyle::new()
            .with_background(ColorVal::literal(Color::TRANSPARENT))
            .with_foreground(ColorVal::literal(colors.text_muted))
            .with_border_color(ColorVal::literal(colors.input_border))
            .with_border_widths(Edges::all(Px(1.0)))
            .with_corner_radii(Corners::all(rad.sm()))
            .with_font_size(fs.xs())
    };
    let entry = StyleEntry::new()
        .with_layout(layout)
        .with_paint(paint)
        .with_cursor(CursorIcon::Pointer)
        .with_transition(TransitionSpec::fast());
    let entry = if active {
        entry.with_variants(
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
    } else {
        entry.with_variants(
            VariantSet::new()
                .with_rule(
                    StateMask::HOVER,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(colors.active_row))
                        .with_foreground(ColorVal::literal(colors.text_body))
                        .with_border_color(ColorVal::literal(colors.border_hover)),
                )
                .with_rule(
                    StateMask::ACTIVE,
                    PaintOverride::new()
                        .with_background(ColorVal::literal(colors.active_surface))
                        .with_foreground(ColorVal::literal(colors.text_body)),
                ),
        )
    };
    intern(setup, entry)
}

use crate::workbench_app::chrome::tokens::{
    CONTROL_GAP as BADGE_PAD_X, FONT_SUB_XS as BADGE_FONT, HEADER_TITLE_MIN_W as LINE_NUM_COL_W,
};

/// Registers the rounded pill badge displaying a file group's hit count.
fn register_count_badge(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let sp = kpui::style::tokens::SpacingScale::default();
    let rad = kpui::style::tokens::RadiusScale::default();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::FitContent)
                    .with_height(Sizing::Fixed(sp.s16()))
                    .with_padding(Edges::new(Px(0.0), BADGE_PAD_X, Px(0.0), BADGE_PAD_X))
                    .with_align_items(AlignItems::Center)
                    .with_justify_content(JustifyContent::Center),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(colors.active_row))
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_corner_radii(Corners::all(rad.lg()))
                    .with_font_size(BADGE_FONT),
            ),
    )
}

/// Registers the fixed right-aligned dimmed line number column for hit rows.
fn register_line_number_col(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let fs = kpui::style::tokens::FontScale::default();
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::Fixed(LINE_NUM_COL_W))
                    .with_height(Sizing::FitContent)
                    .with_align_items(AlignItems::End)
                    .with_justify_content(JustifyContent::End),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.text_dim))
                    .with_font_size(fs.xs()),
            ),
    )
}

/// Registers a clipped Find in Files match row with generous right padding.
fn register_find_result_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    selected: bool,
) -> Result<StyleId, RegisterError> {
    let fs = kpui::style::tokens::FontScale::default();
    let row_h = crate::workbench_app::geometry::TREE_ROW;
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
                LayoutStyle::new()
                    .with_display(DisplayMode::FlexRow)
                    .with_width(Sizing::Grow {
                        weight: 1.0,
                        min: Some(Px(0.0)),
                        max: None,
                    })
                    .with_height(Sizing::Fixed(Px(row_h)))
                    .with_padding(Edges::new(Px(0.0), Px(12.0), Px(0.0), Px(8.0)))
                    .with_align_items(AlignItems::Center)
                    .with_gap(BADGE_PAD_X)
                    .with_overflow(OverflowAxes::all(Overflow::Clip)),
            )
            .with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(base_bg))
                    .with_foreground(ColorVal::literal(colors.text_body))
                    .with_corner_radii(Corners::all(Px(
                        crate::workbench_app::chrome::tokens::RADIUS_LIST_ROW,
                    )))
                    .with_font_size(fs.base()),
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

/// Registers single-line ellipsized text for Find in Files locations and match snippets.
fn register_find_result_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    grow_to_fill: bool,
) -> Result<StyleId, RegisterError> {
    let fs = kpui::style::tokens::FontScale::default();
    let width = if grow_to_fill {
        Sizing::Grow {
            weight: 1.0,
            min: Some(Px(0.0)),
            max: None,
        }
    } else {
        Sizing::FitContent
    };
    intern(
        setup,
        StyleEntry::new()
            .with_layout(
                LayoutStyle::new()
                    .with_width(width)
                    .with_height(Sizing::FitContent)
                    .with_overflow(OverflowAxes::all(Overflow::Clip))
                    .with_text_overflow(TextOverflow::Ellipsis),
            )
            .with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(foreground))
                    .with_font_size(fs.base())
                    .with_white_space(WhiteSpace::NoWrap),
            ),
    )
}

/// Interns one checked style entry and preserves the application's error contract.
fn intern(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    entry: StyleEntry,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(entry)
        .map_err(|_| RegisterError::RegistryFull)
}
