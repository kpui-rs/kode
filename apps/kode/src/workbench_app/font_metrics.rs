// @author kongweiguang
#![deny(unsafe_code)]

//! Cached DirectWrite-measured font advances replacing all guessed character-width constants.
//!
//! Measurement uses the same bundled application fonts and the same active
//! [`crate::workbench_app::typography`] family the editor renders with, so the monospace cell
//! width can never drift from the glyphs on screen (`no measure-with-one-font, paint-with-another`).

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

/// Returns the real DirectWrite shaped monospace cell width for `font_size_px` at `scale`.
///
/// Results are cached per `(font_size_q4, scale_q4)` in `kpui::kit::font_advance::FontAdvanceCache`
/// so hot editor/terminal frames perform zero shaping overhead while staying exact across DPI and
/// font-size changes.
#[must_use]
pub(crate) fn mono_cell_width_px_at_scale(font_size_px: f32, scale: f64) -> f32 {
    let size = if font_size_px.is_finite() && font_size_px > 0.0 {
        font_size_px
    } else {
        crate::workbench_app::chrome::tokens::CODE_FONT
    };
    let clamped_scale = if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    };
    let family = crate::workbench_app::typography::resolved_code_font_family();
    let measure = |s: f32, sc: f32| {
        measure_mono_native(&family, s, f64::from(sc))
            .or_else(|| Some((s * CASCADIA_MONO_ADVANCE_RATIO).max(4.0)))
    };
    cache().lock().map_or_else(
        |_| {
            measure_mono_native(&family, size, clamped_scale)
                .unwrap_or_else(|| (size * CASCADIA_MONO_ADVANCE_RATIO).max(4.0))
        },
        |mut guard| guard.get_or_measure_mono(size, clamped_scale as f32, measure),
    )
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
    let size = if font_size_px.is_finite() && font_size_px > 0.0 {
        font_size_px
    } else {
        crate::workbench_app::chrome::tokens::UI_FONT
    };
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
    cache().lock().map_or_else(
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
    )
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
