// @author kongweiguang
#![deny(unsafe_code)]

//! Cached font-aware tab label width measurement.
//!
//! Uses DirectWrite shaping against the bundled UI font on Windows so tab-rail budgeting matches
//! rendered glyph advances down to the sub-pixel. Non-Windows targets (and uncalibrated fallback
//! paths) use proportional factors conservatively calibrated against DirectWrite measurements so
//! tabs spill into `[v]` overflow cleanly instead of overflowing past the rail clip boundary.

use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(windows)]
use std::sync::OnceLock;

use crate::workbench_app::font_metrics::ui_char_width_px;

/// Maximum cached `(font_q4, label)` entries per thread before clearing to stay bounded.
const MAX_CACHE_ENTRIES: usize = 256;

thread_local! {
    static TAB_LABEL_WIDTH_CACHE: RefCell<HashMap<(u32, String), f32>> =
        RefCell::new(HashMap::new());
}

#[cfg(windows)]
fn ui_measure_backend() -> Option<&'static kpui::text_windows::DirectWriteBackend> {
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
fn measure_native_ui_text_px(text: &str, font_px: f32) -> Option<f32> {
    use kpui::text::{FontFamily, ParagraphRequest, TextBackend, TextSpanStyle};
    use kpui::types::Px;

    let backend = ui_measure_backend()?;
    let req = ParagraphRequest::new(text, TextSpanStyle::new(Px(font_px)))
        .with_font_family_spec(FontFamily::UiSans);
    let layout = backend.layout_paragraph(&req).ok()?;
    let width = layout.metrics().advance_bounds().width.0;
    (width.is_finite() && width >= 0.0).then_some(width)
}

#[cfg(not(windows))]
fn measure_native_ui_text_px(_text: &str, _font_px: f32) -> Option<f32> {
    None
}

/// Conservatively calibrated proportional fallback matching DirectWrite `UiSans` advances.
///
/// `ui_char_width_px` calibrates on `"abcdefghij"`, which includes narrow `i`/`j`/`f` glyphs, so
/// typical lowercase letters exceed `1.0x` that sample average and `m`/`w` reach `~1.6x`.
pub(super) fn estimate_proportional_text_px(text: &str, font_px: f32) -> f32 {
    let ascii = ui_char_width_px(font_px, true);
    let cjk = ui_char_width_px(font_px, false);
    text.chars()
        .map(|ch| {
            if !ch.is_ascii() {
                cjk
            } else if matches!(ch, 'M' | 'W') {
                ascii * 1.72
            } else if matches!(ch, 'm' | 'w') {
                ascii * 1.62
            } else if ch.is_ascii_uppercase() {
                ascii * 1.32
            } else if matches!(ch, 'i' | 'l' | 'j' | '.' | ',' | ':' | ';' | '!' | '|') {
                ascii * 0.58
            } else if matches!(ch, 'f' | 'r' | 't' | '-' | ' ') {
                ascii * 0.78
            } else if ch.is_ascii_digit() || ch == '_' {
                ascii * 1.08
            } else {
                ascii * 1.12
            }
        })
        .sum()
}

/// Measures rendered UI tab-label width in logical pixels (cached DirectWrite on Windows).
pub(super) fn measure_tab_text_px(text: &str, font_px: f32) -> f32 {
    if text.is_empty() || !font_px.is_finite() || font_px <= 0.0 {
        return 0.0;
    }
    let font_q4 = (font_px * 4.0).round() as u32;
    let cached = TAB_LABEL_WIDTH_CACHE.with(|cell| {
        cell.borrow()
            .get(&(font_q4, text.to_owned()))
            .copied()
    });
    if let Some(width) = cached {
        return width;
    }
    let measured = measure_native_ui_text_px(text, font_px)
        .unwrap_or_else(|| estimate_proportional_text_px(text, font_px));
    TAB_LABEL_WIDTH_CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if map.len() >= MAX_CACHE_ENTRIES {
            map.clear();
        }
        map.insert((font_q4, text.to_owned()), measured);
    });
    measured
}
