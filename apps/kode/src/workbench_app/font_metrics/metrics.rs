// @author kongweiguang
#![deny(unsafe_code)]

//! Immutable [`TextMetrics`] snapshot derived from C3's [`EditorTypography`].
//!
//! One value carries every glyph geometry the editor, terminal, pointer hit-testing, IME
//! candidate box, completion popup, and overview markers need: the monospace cell width, the
//! line height, the baseline offset, the DPI scale, and the font generation. Reading a single
//! object everywhere guarantees that the rectangle used to paint a cell is the exact rectangle
//! used to hit-test and to anchor overlays, so caret/selection/candidate drift can never appear.
//!
//! The struct is intentionally a plain value: constructing a preview snapshot (Settings) cannot
//! mutate the live editor's metrics because there is no shared mutable state behind it.

use crate::workbench_app::chrome::tokens::CASCADIA_MONO_ADVANCE_RATIO;
use crate::workbench_app::typography;

/// Fraction of the line box occupied by the typographic ascent (baseline placement only).
///
/// This is a stable vertical anchor ratio, not a character-width estimate: it never feeds into
/// horizontal cell math, so it cannot reintroduce the removed `7.0`/`8.5` width guesswork.
const BASELINE_ASCENT_RATIO: f32 = 0.8;

/// Immutable glyph metrics shared by every code surface for one font generation and DPI scale.
#[allow(
    dead_code,
    reason = "C4 TextMetrics exposes the full geometry contract (cell/line/baseline/DPI/generation) for editor, terminal, hit-test and popup consumers; not every accessor is read on every path yet"
)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct TextMetrics {
    cell_width_px: f32,
    line_height_px: f32,
    baseline_px: f32,
    dpi_scale: f32,
    font_generation: u64,
}

#[allow(
    dead_code,
    reason = "Full C4 TextMetrics contract; individual accessors are consumed across code surfaces over time"
)]
impl TextMetrics {
    /// Builds a snapshot from explicit component values, sanitizing non-finite inputs.
    fn new(cell_width_px: f32, line_height_px: f32, dpi_scale: f32, font_generation: u64) -> Self {
        let cell = sanitize_positive(cell_width_px, 1.0);
        let line_h = sanitize_positive(line_height_px, 1.0);
        let scale = sanitize_scale(dpi_scale);
        Self {
            cell_width_px: cell,
            line_height_px: line_h,
            baseline_px: line_h * BASELINE_ASCENT_RATIO,
            dpi_scale: scale,
            font_generation,
        }
    }

    /// Returns metrics for the installed [`EditorTypography`] at the logical reference scale.
    ///
    /// Prefer [`TextMetrics::for_font_size`] on per-frame surfaces so a live font-size change is
    /// reflected immediately; this constructor reads the process-wide typography snapshot.
    #[must_use]
    pub(crate) fn current() -> Self {
        let typo = typography::current();
        let size = f32::from(typo.size_px());
        let cell = super::mono_cell_width_px_at_scale(size, 1.0);
        Self::new(
            cell,
            f32::from(typo.line_height_px()),
            1.0,
            typo.generation(),
        )
    }

    /// Returns metrics for a live font size using the resolved code family the renderer paints.
    ///
    /// This is the single per-frame constructor shared by editor paint, terminal geometry,
    /// pointer hit-testing, and IME/popup anchors, so all of them derive from one measured cell.
    /// Line height comes from the canonical `20/13` baseline ratio so editor rows and terminal
    /// rows share one vertical pitch for the same configured size.
    #[must_use]
    pub(crate) fn for_font_size(font_size_px: f32) -> Self {
        Self::for_font_size_at_scale(font_size_px, 1.0)
    }

    /// Returns metrics for a live font size measured at the caller's real `scale_factor`.
    #[must_use]
    pub(crate) fn for_font_size_at_scale(font_size_px: f32, dpi_scale: f32) -> Self {
        let size = sanitize_positive(font_size_px, crate::theme::metrics::CODE_FONT);
        let scale = sanitize_scale(dpi_scale);
        let cell = super::mono_cell_width_px_at_scale(size, f64::from(scale));
        Self::new(
            cell,
            crate::theme::metrics::code_line_height_px(size),
            scale,
            typography::current().generation(),
        )
    }

    /// Measures metrics for an explicit family/size at an explicit DPI scale.
    ///
    /// Used by the scale-sweep boundary tests and by Settings previews that must not disturb the
    /// installed typography. Family resolution is lenient: a missing family falls back to the
    /// measured bundled advance rather than an opaque system face.
    #[must_use]
    pub(crate) fn for_family_at_scale(family: &str, font_size_px: f32, dpi_scale: f32) -> Self {
        let size = sanitize_positive(font_size_px, crate::theme::metrics::CODE_FONT);
        let scale = sanitize_scale(dpi_scale);
        let cell = super::measure_mono_native(family, size, f64::from(scale))
            .unwrap_or_else(|| (size * CASCADIA_MONO_ADVANCE_RATIO * scale).max(4.0));
        let line_h = crate::theme::metrics::code_line_height_px(size) * scale;
        Self::new(cell, line_h, scale, 0)
    }

    /// Builds an isolated preview snapshot from a draft font config without touching live state.
    ///
    /// Settings must show the pending family/size before Apply; measuring here keeps the live
    /// [`TextMetrics::current`] generation and cell width unchanged until the user commits.
    #[must_use]
    pub(crate) fn preview_from_config(
        font: &kode_core::workbench::EditorFontConfig,
        font_size_px: u8,
    ) -> Self {
        let size = f32::from(font_size_px.max(1));
        let cell = super::measure_mono_native(&font.family, size, 1.0)
            .unwrap_or_else(|| (size * CASCADIA_MONO_ADVANCE_RATIO).max(4.0));
        Self::new(
            cell,
            crate::theme::metrics::code_line_height_px(size),
            1.0,
            0,
        )
    }

    /// Returns the monospace cell advance in logical pixels.
    #[must_use]
    pub(crate) const fn cell_width_px(self) -> f32 {
        self.cell_width_px
    }

    /// Returns the visual row height in logical pixels.
    #[must_use]
    pub(crate) const fn line_height_px(self) -> f32 {
        self.line_height_px
    }

    /// Returns the baseline offset from the row top in logical pixels.
    #[must_use]
    pub(crate) const fn baseline_px(self) -> f32 {
        self.baseline_px
    }

    /// Returns the DPI scale this snapshot was measured at.
    #[must_use]
    pub(crate) const fn dpi_scale(self) -> f32 {
        self.dpi_scale
    }

    /// Returns the font generation this snapshot belongs to.
    #[must_use]
    pub(crate) const fn font_generation(self) -> u64 {
        self.font_generation
    }

    /// Number of whole cells that fit in `available_px` (never zero so callers can clamp).
    #[must_use]
    pub(crate) fn columns_for_width(self, available_px: f32) -> usize {
        if !available_px.is_finite() || available_px <= 0.0 {
            return 0;
        }
        (available_px / self.cell_width_px).floor().max(0.0) as usize
    }

    /// Number of whole rows that fit in `available_px` of vertical space.
    #[must_use]
    pub(crate) fn rows_for_height(self, available_px: f32) -> usize {
        if !available_px.is_finite() || available_px <= 0.0 {
            return 0;
        }
        (available_px / self.line_height_px).floor().max(0.0) as usize
    }

    /// Maps a horizontal pixel offset to its zero-based cell column (floor, clamped at `0`).
    #[must_use]
    pub(crate) fn column_at_x(self, x_px: f32) -> usize {
        if !x_px.is_finite() || x_px <= 0.0 {
            return 0;
        }
        (x_px / self.cell_width_px).floor().max(0.0) as usize
    }

    /// Maps a zero-based cell column to its left pixel edge relative to the text origin.
    #[must_use]
    pub(crate) fn x_for_column(self, column: usize) -> f32 {
        column as f32 * self.cell_width_px
    }
}

fn sanitize_positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn sanitize_scale(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value.clamp(0.5, 4.0)
    } else {
        1.0
    }
}
