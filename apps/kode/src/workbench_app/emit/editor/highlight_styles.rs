// @author kongweiguang
#![deny(unsafe_code)]

//! Semantic style tokens for multi-layer editor highlights and Git gutter bars.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, DisplayMode, Edges, LayoutStyle, PaintStyle, Px, Sizing,
    StyleEntry, StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners};

use crate::workbench_app::chrome::ChromeStyles;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered `StyleId` set driving layered editor highlights and Git gutter indicators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditorHighlightStyles {
    pub(crate) word_occurrence_bg: StyleId,
    pub(crate) find_all_bg: StyleId,
    pub(crate) find_active_bg: StyleId,
    pub(crate) bracket_match_bg: StyleId,
    pub(crate) selection_bg: StyleId,
    pub(crate) selection_inactive_bg: StyleId,
    pub(crate) diagnostic_error: StyleId,
    pub(crate) diagnostic_warning: StyleId,
    pub(crate) hover_link: StyleId,
    pub(crate) git_added_bar: StyleId,
    pub(crate) git_modified_bar: StyleId,
    pub(crate) git_deleted_bar: StyleId,
    pub(crate) inlay_hint_row: StyleId,
    pub(crate) inlay_hint_pill: StyleId,
    pub(crate) inlay_hint_text: StyleId,
    pub(crate) inlay_hint_gap: StyleId,
    pub(crate) line_num_col: StyleId,
    pub(crate) fold_pill: StyleId,
    pub(crate) fold_pill_text: StyleId,
}

/// Computes high-visibility `(selection, selection_inactive, word_occurrence)` fills for a theme.
///
/// Solid sRGB mixes against `colors.card` guarantee unmistakable selection contrast on both
/// GPU and CPU backends while preserving readable syntax foreground contrast across all 8 themes.
pub(crate) fn selection_palette_for(colors: ThemeColors, is_dark: bool) -> (Color, Color, Color) {
    if is_dark {
        (
            kpui::kit::mix(colors.accent, colors.card, 0.65),
            kpui::kit::mix(colors.accent, colors.card, 0.34),
            kpui::kit::with_alpha(colors.accent, 0.14),
        )
    } else {
        (
            kpui::kit::mix(colors.accent, colors.card, 0.38),
            kpui::kit::mix(colors.accent, colors.card, 0.22),
            kpui::kit::with_alpha(colors.accent, 0.10),
        )
    }
}

impl EditorHighlightStyles {
    /// Registers dedicated highlight and Git gutter styles for one theme appearance.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
        is_dark: bool,
    ) -> Result<Self, RegisterError> {
        let (selection, selection_inactive, word_occurrence) =
            selection_palette_for(colors, is_dark);
        let find_all = kpui::kit::with_alpha(colors.warn, 0.32);
        let find_active = kpui::kit::with_alpha(colors.warn, 0.54);
        let bracket_match = kpui::kit::with_alpha(colors.accent, 0.30);
        let selection_style = if is_dark {
            intern_bg(setup, selection)?
        } else {
            // Light themes add a crisp 1px accent outline so selection stays unmistakable.
            intern_bg_bordered(setup, selection, kpui::kit::with_alpha(colors.accent, 0.72))?
        };
        Ok(Self {
            word_occurrence_bg: intern_bg(setup, word_occurrence)?,
            find_all_bg: intern_bg(setup, find_all)?,
            find_active_bg: intern_bg(setup, find_active)?,
            bracket_match_bg: intern_bg(setup, bracket_match)?,
            selection_bg: selection_style,
            selection_inactive_bg: intern_bg(setup, selection_inactive)?,
            diagnostic_error: intern_fg(setup, colors.err)?,
            diagnostic_warning: intern_fg(setup, colors.warn)?,
            hover_link: intern_fg(setup, colors.accent)?,
            git_added_bar: intern_gutter_bar(setup, colors.git_a)?,
            git_modified_bar: intern_gutter_bar(setup, colors.git_m)?,
            git_deleted_bar: intern_gutter_bar(setup, colors.git_d)?,
            inlay_hint_row: intern_inlay_row(setup)?,
            inlay_hint_pill: intern_inlay_pill(setup, colors, is_dark)?,
            inlay_hint_text: intern_inlay_text(setup, colors)?,
            inlay_hint_gap: intern_inlay_gap(setup)?,
            line_num_col: intern_line_num_col(setup)?,
            fold_pill: intern_fold_pill(setup, colors, is_dark)?,
            fold_pill_text: intern_fold_pill_text(setup, colors)?,
        })
    }

    /// Derives safe fallback styles from the currently registered `ChromeStyles`.
    ///
    /// Keeps selection, diagnostics, and Git bar styling operational before `chrome/layout.rs`
    /// registers dedicated translucent highlight entries.
    pub(crate) const fn fallback_from_chrome(styles: &ChromeStyles) -> Self {
        Self {
            word_occurrence_bg: styles.shell.editor.row_active,
            find_all_bg: styles.shell.editor.selection_bg,
            find_active_bg: styles.shell.editor.tab_accent,
            bracket_match_bg: styles.shell.editor.selection_bg,
            selection_bg: styles.shell.editor.selection_bg,
            selection_inactive_bg: styles.shell.editor.row_active,
            diagnostic_error: styles.text.error,
            diagnostic_warning: styles.text.warn,
            hover_link: styles.text.accent,
            git_added_bar: styles.text.git_a,
            git_modified_bar: styles.text.git_m,
            git_deleted_bar: styles.text.git_d,
            inlay_hint_row: styles.shell.frame.fit_row,
            inlay_hint_pill: styles.shell.editor.row_active,
            inlay_hint_text: styles.text.dim,
            inlay_hint_gap: styles.shell.frame.fit_row,
            line_num_col: styles.shell.frame.fit_row,
            fold_pill: styles.shell.editor.row_active,
            fold_pill_text: styles.text.dim,
        }
    }
}

/// Registers a background-only highlight style so renderer resolves `background()`.
fn intern_bg(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new()
                .with_paint(PaintStyle::new().with_background(ColorVal::literal(background))),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a background highlight style carrying a crisp 1px outline border.
fn intern_bg_bordered(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    background: Color,
    border: Color,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_background(ColorVal::literal(background))
                    .with_border_color(ColorVal::literal(border))
                    .with_border_widths(Edges::all(Px(1.0))),
            ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a foreground-only decoration style so renderer resolves `foreground()`.
fn intern_fg(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new()
                .with_paint(PaintStyle::new().with_foreground(ColorVal::literal(foreground))),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

use crate::workbench_app::chrome::tokens::TIGHT_GAP as GUTTER_BAR_W;

/// Registers a crisp 2px full-row-height Git gutter bar indicator style.
fn intern_gutter_bar(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    color: Color,
) -> Result<StyleId, RegisterError> {
    let sp = kpui::style::tokens::SpacingScale::default();
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    LayoutStyle::new()
                        .with_width(Sizing::Fixed(GUTTER_BAR_W))
                        .with_height(Sizing::Fixed(sp.s16())),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(color))
                        .with_foreground(ColorVal::literal(color)),
                ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a zero-padding horizontal container wrapping interleaved inline inlay hints.
fn intern_inlay_row(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new().with_layout(
                LayoutStyle::new()
                    .with_display(DisplayMode::FlexRow)
                    .with_width(Sizing::FitContent)
                    .with_height(Sizing::FitContent)
                    .with_align_items(AlignItems::Center),
            ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a subtle theme-matched pill background for one inline LSP inlay hint.
fn intern_inlay_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    is_dark: bool,
) -> Result<StyleId, RegisterError> {
    use super::inlay_hints::{INLAY_PILL_BORDER_X_PX, INLAY_PILL_PAD_X_PX};
    let bg = kpui::kit::with_alpha(colors.text_muted, if is_dark { 0.14 } else { 0.11 });
    let border = kpui::kit::with_alpha(colors.text_muted, if is_dark { 0.18 } else { 0.14 });
    let pad_x = Px(INLAY_PILL_PAD_X_PX as f32);
    let border_w = Px(INLAY_PILL_BORDER_X_PX as f32);
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    LayoutStyle::new()
                        .with_display(DisplayMode::FlexRow)
                        .with_width(Sizing::FitContent)
                        .with_height(Sizing::FitContent)
                        .with_padding(Edges::new(Px(1.0), pad_x, Px(1.0), pad_x))
                        .with_align_items(AlignItems::Center),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(bg))
                        .with_border_color(ColorVal::literal(border))
                        .with_border_widths(Edges::all(border_w))
                        .with_corner_radii(Corners::all(Px(3.0))),
                ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers crisp muted monospace typography matching the active code font inside hint pills.
fn intern_inlay_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let size = (crate::workbench_app::chrome::tokens::CODE_FONT - 1.0).max(10.0);
    setup
        .intern_style(
            StyleEntry::new().with_paint(
                PaintStyle::new()
                    .with_foreground(ColorVal::literal(colors.text_muted))
                    .with_font_size(Px(size))
                    .with_font_family(crate::workbench_app::typography::code_font_family_spec()),
            ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a tiny fixed spacer for LSP `paddingLeft` / `paddingRight` inlay hint gaps.
fn intern_inlay_gap(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new().with_layout(
                LayoutStyle::new()
                    .with_width(Sizing::Fixed(Px(super::inlay_hints::INLAY_GAP_PX as f32)))
                    .with_height(Sizing::Fixed(Px(1.0))),
            ),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers a zero-padding right-aligned container keeping line-number columns strictly aligned.
fn intern_line_num_col(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    LayoutStyle::new()
                        .with_display(DisplayMode::FlexRow)
                        .with_width(Sizing::FitContent)
                        .with_height(Sizing::FitContent)
                        .with_align_items(AlignItems::Center)
                        .with_justify_content(JustifyContent::End),
                )
                .with_cursor(CursorIcon::Default),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Computes `(fill, border)` for the collapsed `...` fold pill across Dark and Light themes.
///
/// Dark themes keep the elevated surface and divider hairline; Light themes tint the fill subtly
/// off the editor canvas and strengthen the border so the pill stands out cleanly while preserving
/// WCAG AA contrast for `colors.text_muted`.
pub(crate) fn fold_pill_palette_for(colors: ThemeColors, is_dark: bool) -> (Color, Color) {
    if is_dark {
        (colors.card_elevated, colors.divider)
    } else {
        (
            kpui::kit::mix(colors.text_muted, colors.card, 0.09),
            kpui::kit::mix(colors.text_muted, colors.input_border, 0.55),
        )
    }
}

/// Registers the clickable rounded `...` pill badge shown after collapsed fold header lines.
fn intern_fold_pill(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
    is_dark: bool,
) -> Result<StyleId, RegisterError> {
    let (bg, border) = fold_pill_palette_for(colors, is_dark);
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(
                    LayoutStyle::new()
                        .with_display(DisplayMode::FlexRow)
                        .with_width(Sizing::FitContent)
                        .with_height(Sizing::Fixed(Px(16.0)))
                        .with_padding(Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(6.0)))
                        .with_align_items(AlignItems::Center)
                        .with_justify_content(JustifyContent::Center),
                )
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(bg))
                        .with_border_color(ColorVal::literal(border))
                        .with_border_widths(Edges::all(Px(1.0)))
                        .with_corner_radii(Corners::all(Px(3.0))),
                )
                .with_cursor(CursorIcon::Pointer),
        )
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers muted monospace typography for the clickable `...` fold pill label.
fn intern_fold_pill_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    colors: ThemeColors,
) -> Result<StyleId, RegisterError> {
    let size = (crate::workbench_app::chrome::tokens::CODE_FONT - 1.0).max(10.0);
    setup
        .intern_style(
            StyleEntry::new()
                .with_paint(
                    PaintStyle::new()
                        .with_foreground(ColorVal::literal(colors.text_muted))
                        .with_font_size(Px(size))
                        .with_font_family(crate::workbench_app::typography::code_font_family_spec()),
                )
                .with_cursor(CursorIcon::Pointer),
        )
        .map_err(|_| RegisterError::RegistryFull)
}
