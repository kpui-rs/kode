// @author kongweiguang
#![deny(unsafe_code)]

//! Cached DirectWrite-measured font advances replacing all guessed character-width constants.
//!
//! Measurement uses the same bundled application fonts and the same active
//! [`crate::workbench_app::typography`] family the editor renders with, so the monospace cell
//! width can never drift from the glyphs on screen (`no measure-with-one-font, paint-with-another`).

use std::cell::RefCell;
use std::sync::{Mutex, OnceLock};

use kpui::kit::font_advance::FontAdvanceCache;
use kpui::types::ScaleFactor;

use crate::workbench_app::chrome::tokens::{
    CASCADIA_MONO_ADVANCE_RATIO, UI_ASCII_ADVANCE_RATIO, UI_CJK_ADVANCE_RATIO,
};

mod metrics;

pub(crate) use self::metrics::TextMetrics;

/// Shared font-advance cache backed by `kpui::kit::font_advance::FontAdvanceCache`.
fn cache() -> &'static Mutex<FontAdvanceCache> {
    static CACHE: OnceLock<Mutex<FontAdvanceCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(FontAdvanceCache::new()))
}

#[cfg(windows)]
fn measure_backend() -> Option<&'static kpui::text_windows::DirectWriteBackend> {
    static BACKEND: OnceLock<Option<kpui::text_windows::DirectWriteBackend>> = OnceLock::new();
    BACKEND
        .get_or_init(|| {
            let fonts = crate::font_bundle::application_fonts();
            kpui::text_windows::DirectWriteBackend::try_new_with_fonts_lenient(&fonts)
                .ok()
                .map(|(backend, _errors)| backend)
        })
        .as_ref()
}

#[cfg(windows)]
fn measure_mono_native(family: &str, em_size_px: f32, scale: f64) -> Option<f32> {
    use kpui::text::{ParagraphRequest, TextBackend, TextSpanStyle};
    use kpui::types::Px;

    let backend = measure_backend()?;
    let scale_factor = ScaleFactor::new(scale.clamp(0.5, 4.0)).ok()?;
    let req = ParagraphRequest::new("M", TextSpanStyle::new(Px(em_size_px)))
        .with_font_family(family)
        .with_scale_factor(scale_factor);
    let layout = backend.layout_paragraph(&req).ok()?;
    let advance = layout
        .runs()
        .first()
        .and_then(|run| run.glyphs().first())
        .map_or_else(
            || layout.metrics().advance_bounds().width.0,
            |g| g.advance.0,
        );
    (advance.is_finite() && advance > 0.0).then_some(advance)
}

#[cfg(not(windows))]
fn measure_mono_native(_family: &str, _em_size_px: f32, _scale: f64) -> Option<f32> {
    None
}

#[cfg(windows)]
fn measure_ui_glyph_native(sample: &str, em_size_px: f32) -> Option<f32> {
    use kpui::text::{FontFamily, ParagraphRequest, TextBackend, TextSpanStyle};
    use kpui::types::Px;

    let backend = measure_backend()?;
    let req = ParagraphRequest::new(sample, TextSpanStyle::new(Px(em_size_px)))
        .with_font_family_spec(FontFamily::UiSans);
    let layout = backend.layout_paragraph(&req).ok()?;
    let width = layout.metrics().advance_bounds().width.0;
    (width.is_finite() && width > 0.0).then_some(width / (sample.chars().count().max(1) as f32))
}

#[cfg(not(windows))]
fn measure_ui_glyph_native(_sample: &str, _em_size_px: f32) -> Option<f32> {
    None
}

/// Thread-local fast cache eliminating per-call `String` allocations and double `Mutex` locks.
#[derive(Default)]
struct ThreadAdvanceCache {
    font_gen: u64,
    mono_cells: Vec<(u32, u32, f32)>,
    ui_ascii: Option<(u32, f32)>,
    ui_cjk: Option<(u32, f32)>,
}

thread_local! {
    static THREAD_ADVANCE_CACHE: RefCell<ThreadAdvanceCache> = RefCell::new(ThreadAdvanceCache::default());
}

#[inline]
fn quantize_q4(value: f32, fallback: f32, min: f32, max: f32) -> (f32, u32) {
    let safe = if value.is_finite() && value > 0.0 {
        value.clamp(min, max)
    } else {
        fallback
    };
    (safe, (safe * 4.0).round() as u32)
}

/// Clears both thread-local and shared font-advance caches after a font-family switch.
#[cfg(test)]
pub(crate) fn clear_mono_cell_cache() {
    THREAD_ADVANCE_CACHE.with(|cell| {
        let mut local = cell.borrow_mut();
        local.mono_cells.clear();
        local.ui_ascii = None;
        local.ui_cjk = None;
    });
    if let Ok(mut guard) = cache().lock() {
        guard.clear();
    }
}

/// Fast frame-local monospace cell width lookup with zero `Mutex` locks or `String` allocations.
#[must_use]
pub(crate) fn cell_width_px_at_scale(font_size_px: f32, scale: f64) -> f32 {
    let default_font = crate::workbench_app::chrome::tokens::CODE_FONT;
    let (size, size_key) = quantize_q4(font_size_px, default_font, 1.0, 256.0);
    let clamped_scale = if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let (_, scale_key) = quantize_q4(clamped_scale as f32, 1.0, 0.5, 4.0);
    let font_gen = crate::workbench_app::typography::current().generation();
    if let Some(hit) = THREAD_ADVANCE_CACHE.with(|cell| {
        let mut local = cell.borrow_mut();
        if local.font_gen != font_gen {
            local.font_gen = font_gen;
            local.mono_cells.clear();
            local.ui_ascii = None;
            local.ui_cjk = None;
            return None;
        }
        local
            .mono_cells
            .iter()
            .find(|&&(s, sc, _)| s == size_key && sc == scale_key)
            .map(|&(_, _, w)| w)
    }) {
        return hit;
    }
    let family = crate::workbench_app::typography::resolved_code_font_family();
    let measure = |s: f32, sc: f32| {
        measure_mono_native(&family, s, f64::from(sc))
            .or_else(|| Some((s * CASCADIA_MONO_ADVANCE_RATIO).max(4.0)))
    };
    let width = cache().lock().map_or_else(
        |_| {
            measure_mono_native(&family, size, clamped_scale)
                .unwrap_or_else(|| (size * CASCADIA_MONO_ADVANCE_RATIO).max(4.0))
        },
        |mut guard| guard.get_or_measure_mono(size, clamped_scale as f32, measure),
    );
    THREAD_ADVANCE_CACHE.with(|cell| {
        let mut local = cell.borrow_mut();
        if local.mono_cells.len() >= 16 {
            local.mono_cells.clear();
        }
        local.mono_cells.push((size_key, scale_key, width));
    });
    width
}

/// Returns the real DirectWrite shaped monospace cell width for `font_size_px` at `scale`.
///
/// Results are cached per `(font_size_q4, scale_q4)` in both a thread-local fast slot and
/// `kpui::kit::font_advance::FontAdvanceCache` so hot editor/terminal frames perform zero
/// shaping overhead, zero `String` allocations, and zero lock contention.
#[must_use]
pub(crate) fn mono_cell_width_px_at_scale(font_size_px: f32, scale: f64) -> f32 {
    cell_width_px_at_scale(font_size_px, scale)
}

/// Returns the real shaped monospace cell width at the standard 1x logical reference scale.
#[must_use]
pub(crate) fn mono_cell_width_px(font_size_px: f32) -> f32 {
    mono_cell_width_px_at_scale(font_size_px, 1.0)
}

/// Measures one monospace cell width for an explicit family without touching the shared cache.
///
/// Used by typography tests to prove that switching families re-resolves the measured advance
/// consistently with the family the paint layer will use.
#[cfg(all(windows, test))]
#[must_use]
pub(crate) fn mono_cell_width_for_family(family: &str, font_size_px: f32) -> Option<f32> {
    measure_mono_native(family, font_size_px, 1.0)
}

/// Returns the DirectWrite-measured average UI character width for pill/toolbar budgeting.
#[must_use]
pub(crate) fn ui_char_width_px(font_size_px: f32, is_ascii: bool) -> f32 {
    let default_font = crate::workbench_app::chrome::tokens::UI_FONT;
    let (size, size_key) = quantize_q4(font_size_px, default_font, 1.0, 256.0);
    if let Some(hit) = THREAD_ADVANCE_CACHE.with(|cell| {
        let local = cell.borrow();
        let slot = if is_ascii {
            local.ui_ascii
        } else {
            local.ui_cjk
        };
        slot.filter(|&(k, _)| k == size_key).map(|(_, w)| w)
    }) {
        return hit;
    }
    let measure = |s: f32| {
        if is_ascii {
            measure_ui_glyph_native("abcdefghij", s).or(Some(s * UI_ASCII_ADVANCE_RATIO))
        } else {
            // Non-UI DirectWrite CJK advance calibration sample (6 common ideographs).
            let sample: String = [0x4E2D_u32, 0x6587, 0x5B57, 0x5BBD, 0x6D4B, 0x8BD5]
                .into_iter()
                .filter_map(char::from_u32)
                .collect();
            measure_ui_glyph_native(&sample, s).or(Some(s * UI_CJK_ADVANCE_RATIO))
        }
    };
    let width = cache().lock().map_or_else(
        |_| {
            measure(size).unwrap_or(
                size * if is_ascii {
                    UI_ASCII_ADVANCE_RATIO
                } else {
                    UI_CJK_ADVANCE_RATIO
                },
            )
        },
        |mut guard| guard.get_or_measure_ui(size, is_ascii, measure),
    );
    THREAD_ADVANCE_CACHE.with(|cell| {
        let mut local = cell.borrow_mut();
        if is_ascii {
            local.ui_ascii = Some((size_key, width));
        } else {
            local.ui_cjk = Some((size_key, width));
        }
    });
    width
}

/// Measures a UI string with the cached per-script advances for width budgeting.
#[must_use]
pub(crate) fn text_width_px(text: &str, font_px: f32) -> f32 {
    text.chars()
        .map(|ch| ui_char_width_px(font_px, ch.is_ascii()))
        .sum()
}

/// Truncates a label from the right so it fits inside `max_px` and ends with a crisp ellipsis.
#[must_use]
pub(crate) fn truncate_prefix_with_ellipsis(text: &str, max_px: f32, font_px: f32) -> String {
    if text_width_px(text, font_px) <= max_px {
        return text.to_owned();
    }
    let ellipsis_w = ui_char_width_px(font_px, false);
    if max_px <= ellipsis_w {
        return "…".to_owned();
    }
    let budget = max_px - ellipsis_w;
    let mut used = 0.0_f32;
    let mut out = String::new();
    for ch in text.chars() {
        let w = ui_char_width_px(font_px, ch.is_ascii());
        if used + w > budget {
            break;
        }
        used += w;
        out.push(ch);
    }
    while out.ends_with('\\') || out.ends_with('/') {
        out.pop();
    }
    if out.is_empty() {
        "…".to_owned()
    } else {
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_width_px_at_scale_matches_mono_cache_across_dpi_tiers() {
        clear_mono_cell_cache();
        for scale in [1.0_f64, 1.25, 1.5, 2.0] {
            let cold = cell_width_px_at_scale(14.0, scale);
            let warm = cell_width_px_at_scale(14.0, scale);
            let via_mono = mono_cell_width_px_at_scale(14.0, scale);
            assert!((cold - warm).abs() < f32::EPSILON);
            assert!((warm - via_mono).abs() < f32::EPSILON);
            assert!(warm > 5.0 && warm < 20.0);
        }
    }

    #[test]
    fn measured_mono_and_ui_advances_scale_linearly() {
        let m13 = mono_cell_width_px(13.0);
        let m26 = mono_cell_width_px(26.0);
        assert!(
            m13 > 5.0 && m13 < 10.0,
            "unexpected 13px mono advance: {m13}"
        );
        assert!(
            ((m26 / m13) - 2.0).abs() < 0.05,
            "expected linear scale: {m13} vs {m26}"
        );
        let ui_a = ui_char_width_px(12.0, true);
        let ui_c = ui_char_width_px(12.0, false);
        assert!(
            ui_a > 3.0 && ui_c > ui_a,
            "expected CJK > ASCII: {ui_a} vs {ui_c}"
        );
    }

    #[test]
    fn prefix_truncation_always_fits_budget_with_crisp_ellipsis() {
        let path = r"C:\kong\personal-projects\kpui\code\kode";
        let fitted = truncate_prefix_with_ellipsis(path, 140.0, 12.0);
        assert!(fitted.ends_with('…'));
        assert!(!fitted.ends_with("..."));
        assert!(text_width_px(&fitted, 12.0) <= 140.0 + 1e-3);
        assert_eq!(truncate_prefix_with_ellipsis("short", 140.0, 12.0), "short");
    }

    #[cfg(windows)]
    #[test]
    fn switching_three_families_remeasures_widths_consistently() {
        use kode_core::workbench::EditorTypography;

        let mut typo = EditorTypography::new("Fira Code");
        let mut widths = Vec::new();
        for family in ["JetBrains Mono", "Cascadia Mono", "Consolas"] {
            typo = typo.with_family(family);
            // Explicit-family measurement must agree with the family the paint layer will use.
            let spec = kpui::types::FontFamily::named(family);
            assert_eq!(spec.resolve_name().as_ref(), family);
            let width = mono_cell_width_for_family(family, 14.0)
                .unwrap_or_else(|| panic!("missing measured width for {family}"));
            assert!(
                width > 4.0 && width < 12.0,
                "implausible width {width} for {family}"
            );
            // Repeated measurement of the same family must be stable.
            let again = mono_cell_width_for_family(family, 14.0)
                .unwrap_or_else(|| panic!("missing second width for {family}"));
            assert!((width - again).abs() < 1e-3, "unstable width for {family}");
            widths.push(width);
        }
        assert_eq!(widths.len(), 3);
        // Generation advances once per distinct family switch (three distinct selections).
        assert_eq!(typo.generation(), 3);
    }
}

#[cfg(test)]
mod c4_tests;
