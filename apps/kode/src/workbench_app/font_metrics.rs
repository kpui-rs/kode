// @author kongweiguang
#![deny(unsafe_code)]

//! Cached DirectWrite-measured font advances replacing all guessed character-width constants.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use kpui::types::ScaleFactor;

use crate::workbench_app::chrome::tokens::{
    CASCADIA_MONO_ADVANCE_RATIO, UI_ASCII_ADVANCE_RATIO, UI_CJK_ADVANCE_RATIO,
};

#[derive(Default)]
struct MetricsCache {
    mono_cells: BTreeMap<(u32, u32), f32>,
    ui_ascii: BTreeMap<u32, f32>,
    ui_cjk: BTreeMap<u32, f32>,
}

fn cache() -> &'static Mutex<MetricsCache> {
    static CACHE: OnceLock<Mutex<MetricsCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(MetricsCache::default()))
}

#[cfg(windows)]
fn measure_mono_native(em_size_px: f32, scale: f64) -> Option<f32> {
    use kpui::text::{FontFamily, ParagraphRequest, TextBackend, TextSpanStyle};
    use kpui::types::Px;

    static BACKEND: OnceLock<Option<kpui::text_windows::DirectWriteBackend>> = OnceLock::new();
    let backend = BACKEND
        .get_or_init(|| kpui::text_windows::DirectWriteBackend::try_new().ok())
        .as_ref()?;
    let scale_factor = ScaleFactor::new(scale.clamp(0.5, 4.0)).ok()?;
    let req = ParagraphRequest::new("M", TextSpanStyle::new(Px(em_size_px)))
        .with_font_family_spec(FontFamily::Mono)
        .with_scale_factor(scale_factor);
    let layout = backend.layout_paragraph(&req).ok()?;
    let advance = layout
        .runs()
        .first()
        .and_then(|run| run.glyphs().first())
        .map_or_else(|| layout.metrics().advance_bounds().width.0, |g| g.advance.0);
    (advance.is_finite() && advance > 0.0).then_some(advance)
}

#[cfg(not(windows))]
fn measure_mono_native(_em_size_px: f32, _scale: f64) -> Option<f32> {
    None
}

#[cfg(windows)]
fn measure_ui_glyph_native(sample: &str, em_size_px: f32) -> Option<f32> {
    use kpui::text::{FontFamily, ParagraphRequest, TextBackend, TextSpanStyle};
    use kpui::types::Px;

    static BACKEND: OnceLock<Option<kpui::text_windows::DirectWriteBackend>> = OnceLock::new();
    let backend = BACKEND
        .get_or_init(|| kpui::text_windows::DirectWriteBackend::try_new().ok())
        .as_ref()?;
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
/// Results are cached per `(font_size_q2, scale_q2)` so hot editor/terminal frames perform zero
/// shaping overhead while staying exact across DPI and font-size changes.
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
    let key = (
        (size * 4.0).round() as u32,
        (clamped_scale * 4.0).round() as u32,
    );
    if let Ok(guard) = cache().lock()
        && let Some(&hit) = guard.mono_cells.get(&key)
    {
        return hit;
    }
    let measured = measure_mono_native(size, clamped_scale)
        .unwrap_or_else(|| (size * CASCADIA_MONO_ADVANCE_RATIO).max(4.0));
    if let Ok(mut guard) = cache().lock() {
        guard.mono_cells.insert(key, measured);
    }
    measured
}

/// Returns the real shaped monospace cell width at the standard 1x logical reference scale.
#[must_use]
pub(crate) fn mono_cell_width_px(font_size_px: f32) -> f32 {
    mono_cell_width_px_at_scale(font_size_px, 1.0)
}

/// Returns the DirectWrite-measured average UI character width for pill/toolbar budgeting.
#[must_use]
pub(crate) fn ui_char_width_px(font_size_px: f32, is_ascii: bool) -> f32 {
    let size = if font_size_px.is_finite() && font_size_px > 0.0 {
        font_size_px
    } else {
        crate::workbench_app::chrome::tokens::UI_FONT
    };
    let key = (size * 4.0).round() as u32;
    if let Ok(guard) = cache().lock() {
        let hit = if is_ascii {
            guard.ui_ascii.get(&key).copied()
        } else {
            guard.ui_cjk.get(&key).copied()
        };
        if let Some(val) = hit {
            return val;
        }
    }
    let measured = if is_ascii {
        measure_ui_glyph_native("abcdefghij", size).unwrap_or(size * UI_ASCII_ADVANCE_RATIO)
    } else {
        // Non-UI DirectWrite CJK advance calibration sample (6 common ideographs).
        let sample: String = [0x4E2D_u32, 0x6587, 0x5B57, 0x5BBD, 0x6D4B, 0x8BD5]
            .into_iter()
            .filter_map(char::from_u32)
            .collect();
        measure_ui_glyph_native(&sample, size).unwrap_or(size * UI_CJK_ADVANCE_RATIO)
    };
    if let Ok(mut guard) = cache().lock() {
        if is_ascii {
            guard.ui_ascii.insert(key, measured);
        } else {
            guard.ui_cjk.insert(key, measured);
        }
    }
    measured
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_mono_and_ui_advances_scale_linearly() {
        let m13 = mono_cell_width_px(13.0);
        let m26 = mono_cell_width_px(26.0);
        assert!(m13 > 5.0 && m13 < 10.0, "unexpected 13px mono advance: {m13}");
        assert!(((m26 / m13) - 2.0).abs() < 0.05, "expected linear scale: {m13} vs {m26}");
        let ui_a = ui_char_width_px(12.0, true);
        let ui_c = ui_char_width_px(12.0, false);
        assert!(ui_a > 3.0 && ui_c > ui_a, "expected CJK > ASCII: {ui_a} vs {ui_c}");
    }
}
