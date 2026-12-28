// @author kongweiguang
#![deny(unsafe_code)]

//! Dedicated Welcome typography, geometry, palette, and semantic style selection.
//!
//! All new sizing comes from `chrome/tokens.rs`; all new colors come from the active
//! `ThemeColors` palette. Registered `ChromeStyles` handles are only borrowed, and this
//! module never references the Settings form containers (`main_col`, `grid_row`,
//! `section_card`, `setting_row`, ...), so the Welcome page cannot regress into a form.

use kpui::prelude::{Color, StyleId};

use crate::theme::KodeThemeId;
use crate::workbench_app::chrome::{ChromeStyles, tokens};
use crate::workbench_app::theme::{ThemeColors, theme_colors_for_preset};

/// Minimum viewport width that keeps the two-column balance; below this the page is one column.
pub(crate) const NARROW_WELCOME_BREAKPOINT_PX: f32 = 800.0;
/// Maximum readable content width as a fraction of the default window width token.
const MAX_CONTENT_WIDTH_RATIO: f32 = 0.75;
/// Minimum content width that keeps two balanced columns comfortable.
const TWO_COLUMN_MIN_CONTENT_RATIO: f32 = 0.6;
/// Maximum number of recent projects rendered before a single "more" row.
pub(crate) const MAX_RECENT_SHOWN: usize = 6;
/// Recent rows kept in the single-column layout so six Start actions still fit above the fold.
pub(crate) const NARROW_RECENT_LIMIT: usize = 4;
/// Fixed Pin/Remove hit slot width; both slots share it so text never shifts near hover.
pub(crate) const RECENT_ACTION_SLOT_PX: f32 = tokens::ICON_GRID_PX + tokens::TIGHT_GAP.0;
/// Gap between the two fixed recent action slots.
pub(crate) const RECENT_ACTION_GAP_PX: f32 = tokens::TIGHT_GAP.0 * 2.0;

/// Palette slice consumed by the Welcome page and its Obsidian Prism K brand mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WelcomePalette {
    pub(crate) frame: Color,
    pub(crate) card: Color,
    pub(crate) card_elevated: Color,
    pub(crate) accent: Color,
    pub(crate) accent_fill: Color,
    pub(crate) accent_soft: Color,
    pub(crate) text_body: Color,
    pub(crate) text_muted: Color,
}

impl WelcomePalette {
    /// Projects the active preset tokens into the small palette the brand mark needs.
    pub(crate) fn from_theme_id(theme_id: &str) -> Self {
        let preset = KodeThemeId::from_id(theme_id).unwrap_or_default();
        Self::from_theme(theme_colors_for_preset(preset))
    }

    /// Projects one full theme token table into the brand palette.
    pub(crate) fn from_theme(colors: ThemeColors) -> Self {
        Self {
            frame: colors.frame,
            card: colors.card,
            card_elevated: colors.card_elevated,
            accent: colors.accent,
            accent_fill: colors.accent_fill,
            accent_soft: colors.accent_soft,
            text_body: colors.text_body,
            text_muted: colors.text_muted,
        }
    }
}

/// Responsive Welcome geometry derived from the canonical spacing and window tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WelcomeMetrics {
    pub(crate) content_x: f32,
    pub(crate) content_w: f32,
    pub(crate) two_column: bool,
    pub(crate) top_gap: f32,
    pub(crate) section_gap: f32,
    pub(crate) brand_mark: f32,
    pub(crate) header_h: f32,
    pub(crate) action_row_h: f32,
    pub(crate) recent_row_h: f32,
    pub(crate) columns_h: f32,
    pub(crate) recent_limit: usize,
    pub(crate) shortcut_columns: usize,
    pub(crate) preferences_stacked: bool,
}

impl WelcomeMetrics {
    /// Computes centered content bounds and vertical rhythm for one editor-surface size.
    pub(crate) fn for_surface(editor_width_px: f32, viewport_width_px: f32) -> Self {
        let sp = tokens::spacing();
        let margin = sp.s24().0;
        let max_content = tokens::DEFAULT_WINDOW_W * MAX_CONTENT_WIDTH_RATIO;
        let safe_editor_width = if editor_width_px.is_finite() {
            editor_width_px.max(tokens::EDITOR_MIN_W)
        } else {
            tokens::DEFAULT_WINDOW_W
        };
        let content_w = (safe_editor_width - margin * 2.0)
            .clamp(tokens::EDITOR_MIN_W, max_content)
            .max(tokens::EDITOR_MIN_W);
        let content_x = ((safe_editor_width - content_w) * 0.5).max(0.0);
        let two_column = is_two_column_layout(viewport_width_px, content_w);
        let action_row_h = sp.s24().0 + sp.s4().0;
        let recent_row_h = sp.s24().0 + sp.s16().0 + tokens::TIGHT_GAP.0;
        let heading_block_h = sp.s24().0 + sp.s6().0;
        let columns_h = if two_column {
            heading_block_h + MAX_RECENT_SHOWN as f32 * recent_row_h + sp.s4().0 + action_row_h
        } else {
            0.0
        };
        let brand_mark = sp.s24().0 * 2.0;
        Self {
            content_x,
            content_w,
            two_column,
            top_gap: sp.s16().0,
            section_gap: sp.s12().0,
            brand_mark,
            header_h: brand_mark + sp.s8().0,
            action_row_h,
            recent_row_h,
            columns_h,
            recent_limit: if two_column {
                MAX_RECENT_SHOWN
            } else {
                NARROW_RECENT_LIMIT
            },
            shortcut_columns: if content_w >= sp.s24().0 * 24.0 { 4 } else { 2 },
            preferences_stacked: content_w < tokens::DEFAULT_WINDOW_W * 0.36,
        }
    }

    /// Number of recent rows to draw for a total entry count.
    pub(crate) const fn visible_recent_rows(&self, total: usize) -> usize {
        recent_visible_count(total, self.recent_limit)
    }

    /// Whether an extra "More Recent Projects..." row is required.
    pub(crate) const fn recent_overflow(&self, total: usize) -> bool {
        recent_has_overflow(total, self.recent_limit)
    }
}

/// Returns whether the viewport is below the single-column Welcome breakpoint.
pub(crate) const fn is_narrow_viewport(viewport_width_px: f32) -> bool {
    viewport_width_px < NARROW_WELCOME_BREAKPOINT_PX
}

/// Returns whether a two-column composition fits the current content width.
pub(crate) const fn is_two_column_layout(viewport_width_px: f32, content_width_px: f32) -> bool {
    !is_narrow_viewport(viewport_width_px)
        && content_width_px >= tokens::DEFAULT_WINDOW_W * TWO_COLUMN_MIN_CONTENT_RATIO
}

/// Caps rendered recent rows without changing the underlying persisted list.
pub(crate) const fn recent_visible_count(total: usize, limit: usize) -> usize {
    if total < limit { total } else { limit }
}

/// Reports whether more recent projects exist than the visible cap.
pub(crate) const fn recent_has_overflow(total: usize, limit: usize) -> bool {
    total > limit
}

/// Semantic Welcome style handles selected from the already-registered chrome token set.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WelcomeStyles<'a> {
    chrome: &'a ChromeStyles,
    pub(crate) palette: WelcomePalette,
    pub(crate) metrics: WelcomeMetrics,
}

impl<'a> WelcomeStyles<'a> {
    /// Builds one Welcome style view for the active theme and editor viewport.
    pub(crate) fn new(
        chrome: &'a ChromeStyles,
        theme_id: &str,
        editor_width_px: f32,
        viewport_width_px: f32,
    ) -> Self {
        Self {
            chrome,
            palette: WelcomePalette::from_theme_id(theme_id),
            metrics: WelcomeMetrics::for_surface(editor_width_px, viewport_width_px),
        }
    }

    /// Full editor-surface background column (no text I-beam cursor on the page canvas).
    pub(crate) fn page(&self) -> StyleId {
        self.chrome.shell.editor.card
    }

    /// Transparent stack used to center the bounded page content.
    pub(crate) fn stage(&self) -> StyleId {
        self.chrome.shell.controls.popup_scrim
    }

    /// Transparent clipped content column.
    pub(crate) fn content(&self) -> StyleId {
        self.chrome.shell.dock.body
    }

    /// Full-width card-colored row used by header and column groups.
    pub(crate) fn row(&self) -> StyleId {
        self.chrome.shell.git_diff.diff_body_row
    }

    /// Fit-content transparent row for compact footer groups.
    pub(crate) fn compact_row(&self) -> StyleId {
        self.chrome.shell.frame.fit_row
    }

    /// Fit-content transparent column with a tight two-line gap.
    pub(crate) fn column(&self) -> StyleId {
        self.chrome.shell.controls.project_text
    }

    /// Flexible transparent spacer.
    pub(crate) fn spacer(&self) -> StyleId {
        self.chrome.shell.frame.spacer
    }

    /// Quiet hover row for high-frequency Start actions.
    pub(crate) fn action_row(&self) -> StyleId {
        self.chrome.shell.controls.menu_item
    }

    /// Two-line recent project row with neutral hover.
    pub(crate) fn recent_row(&self) -> StyleId {
        self.chrome.shell.controls.project_row
    }

    /// Name-and-path column inside one recent row.
    pub(crate) fn recent_text(&self) -> StyleId {
        self.chrome.shell.controls.project_text
    }

    /// Fixed square hover button used for Pin and Remove.
    pub(crate) fn icon_button(&self) -> StyleId {
        self.chrome.shell.controls.icon_button
    }

    /// Keycap pill style for real shortcut hints.
    pub(crate) fn keycap(&self) -> StyleId {
        self.chrome.shortcuts_modal.chord_pill
    }

    /// One-pixel section/footer divider.
    pub(crate) fn divider(&self) -> StyleId {
        self.chrome.shell.controls.menu_separator
    }

    /// Recent-project avatar containers and foreground labels.
    pub(crate) fn project_badges(
        &self,
    ) -> &'a [crate::workbench_app::chrome::layout::ProjectBadgeStyles; 8] {
        &self.chrome.shell.project_badges
    }

    /// Brand title ink (largest bold chrome text).
    pub(crate) fn brand_title(&self) -> StyleId {
        self.chrome.text.heading
    }

    /// Brand tagline ink.
    pub(crate) fn brand_subtitle(&self) -> StyleId {
        self.chrome.text.muted
    }

    /// Section heading ink.
    pub(crate) fn section_title(&self) -> StyleId {
        self.chrome.text.title
    }

    /// Primary row label ink.
    pub(crate) fn body(&self) -> StyleId {
        self.chrome.text.body
    }

    /// Secondary hint ink.
    pub(crate) fn muted(&self) -> StyleId {
        self.chrome.text.muted
    }

    /// Tertiary/path ink.
    pub(crate) fn dim(&self) -> StyleId {
        self.chrome.text.dim
    }

    /// Accent ink for icons and links.
    pub(crate) fn accent(&self) -> StyleId {
        self.chrome.text.accent
    }

    /// Compact 12px status ink for keycaps and footer labels.
    pub(crate) fn status(&self) -> StyleId {
        self.chrome.text.status
    }
}

#[cfg(test)]
pub(crate) const fn recent_action_slot_widths() -> (f32, f32) {
    (RECENT_ACTION_SLOT_PX, RECENT_ACTION_SLOT_PX)
}

#[cfg(test)]
mod metrics_tests {
    use super::*;

    #[test]
    fn narrow_breakpoint_and_column_selection_are_stable() {
        assert!(is_narrow_viewport(799.0));
        assert!(!is_narrow_viewport(800.0));
        assert!(!is_two_column_layout(799.0, 900.0));
        assert!(is_two_column_layout(1280.0, 900.0));
        assert!(!is_two_column_layout(1280.0, 700.0));
        let narrow = WelcomeMetrics::for_surface(720.0, 700.0);
        assert!(!narrow.two_column);
        assert!(narrow.content_w <= 720.0 - tokens::spacing().s24().0 * 2.0 + 0.01);
        assert_eq!(narrow.recent_limit, NARROW_RECENT_LIMIT);
        let wide = WelcomeMetrics::for_surface(1100.0, 1400.0);
        assert!(wide.two_column);
        assert_eq!(wide.recent_limit, MAX_RECENT_SHOWN);
    }

    #[test]
    fn recent_helpers_cap_and_detect_overflow() {
        assert_eq!(recent_visible_count(0, 6), 0);
        assert_eq!(recent_visible_count(5, 6), 5);
        assert_eq!(recent_visible_count(10, 6), 6);
        assert!(!recent_has_overflow(6, 6));
        assert!(recent_has_overflow(7, 6));
        assert_eq!(
            recent_action_slot_widths(),
            (RECENT_ACTION_SLOT_PX, RECENT_ACTION_SLOT_PX)
        );
    }

    #[test]
    fn selected_palette_is_derived_from_the_active_theme_not_literals() {
        let dark = WelcomePalette::from_theme_id("kode-dark");
        let light = WelcomePalette::from_theme_id("kode-light");
        assert_ne!(dark.card, light.card);
        assert_ne!(dark.text_body, light.text_body);
        assert_eq!(dark.accent, KodeThemeId::Dark.tokens().accent);
        let missing = WelcomePalette::from_theme_id("does-not-exist");
        assert_eq!(
            missing,
            WelcomePalette::from_theme(theme_colors_for_preset(KodeThemeId::Dark))
        );
    }
}
