// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded code-folding range projection, indent guides, and density minimap projection.
//!
//! Fold structure is owned by `kode_editor::FoldingMap` per view (see A3); this module only
//! projects the already-computed ranges into 1-based emission ranges for `WorkbenchView`
//! consumers. It never scans source text for folds.

mod indent_guides;
mod minimap_ui;

use std::collections::BTreeSet;

#[allow(
    unused_imports,
    reason = "Active indent guide API exported for editor emission"
)]
pub(crate) use self::indent_guides::{IndentGuide, compute_indent_guides, indent_guide_columns};
pub(crate) use self::minimap_ui::{MinimapBandStyles, emit_minimap_bands, snapshot_to_bands};

/// Safety ceiling on minimap bands accepted from callers.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Used by legacy local band helper tests")
)]
const MAX_MINIMAP_BANDS_CAP: usize = 256;

/// One foldable document range expressed in 1-based inclusive document lines.
///
/// `collapsed` reflects the live per-view collapse flag so emission can render the chevron and
/// hidden-region state without a second fold source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FoldRange {
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
    pub(crate) collapsed: bool,
}

/// Returns leading whitespace width in columns, or `None` for blank/whitespace-only lines.
pub(super) fn non_blank_indent(line: &str, tab_spaces: usize) -> Option<usize> {
    let step = tab_spaces.max(1);
    let mut col = 0_usize;
    for ch in line.chars() {
        match ch {
            ' ' => col += 1,
            '\t' => col += step - (col % step),
            _ => return Some(col),
        }
    }
    None
}

/// One aggregated horizontal band in the editor density minimap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MinimapBand {
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
    pub(crate) density_0_to_4: u8,
    pub(crate) has_change: bool,
}

/// Projects `lines` into at most `max_bands` density bands (0 = blank, 4 = dense code).
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Retained helper superseded by document-wide MinimapSnapshot"
    )
)]
#[must_use]
pub(crate) fn build_minimap_bands(lines: &[&str], max_bands: usize) -> Vec<MinimapBand> {
    build_minimap_bands_with_changes(lines, &BTreeSet::new(), max_bands)
}

/// Projects `lines` into density bands while marking bands intersecting `changed_lines`.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Retained helper superseded by document-wide MinimapSnapshot"
    )
)]
#[must_use]
pub(crate) fn build_minimap_bands_with_changes(
    lines: &[&str],
    changed_lines: &BTreeSet<usize>,
    max_bands: usize,
) -> Vec<MinimapBand> {
    if lines.is_empty() || max_bands == 0 {
        return Vec::new();
    }
    let band_count = lines.len().min(max_bands.min(MAX_MINIMAP_BANDS_CAP));
    let mut bands = Vec::with_capacity(band_count);
    for idx in 0..band_count {
        let start = idx * lines.len() / band_count;
        let next_start = ((idx + 1) * lines.len() / band_count).max(start + 1);
        let end_exclusive = next_start.min(lines.len());
        let end_inclusive = end_exclusive - 1;
        let density_0_to_4 = band_density(&lines[start..end_exclusive]);
        let has_change = changed_lines.range(start..=end_inclusive).next().is_some();
        bands.push(MinimapBand {
            start_line: start,
            end_line: end_inclusive,
            density_0_to_4,
            has_change,
        });
    }
    bands
}

/// Maps a vertical click coordinate inside the minimap to a zero-based target line index.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Wired once interactive minimap pointer scrubbing is hooked"
    )
)]
#[must_use]
pub(crate) fn minimap_click_to_line(
    click_y_px: f32,
    minimap_h_px: f32,
    total_lines: usize,
) -> usize {
    if total_lines <= 1
        || !click_y_px.is_finite()
        || !minimap_h_px.is_finite()
        || minimap_h_px <= 0.0
    {
        return 0;
    }
    let ratio = (click_y_px / minimap_h_px).clamp(0.0, 1.0);
    let max_idx = total_lines - 1;
    ((ratio * max_idx as f32).round() as usize).min(max_idx)
}

/// Computes a quantized 0..=4 visual density bucket for one slice of source lines.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by retained band helper"))]
fn band_density(slice: &[&str]) -> u8 {
    let mut total_non_ws = 0_usize;
    for line in slice {
        total_non_ws += line
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .count()
            .min(80);
    }
    let avg = total_non_ws as f32 / slice.len().max(1) as f32;
    if avg < 0.5 {
        0
    } else if avg < 12.0 {
        1
    } else if avg < 28.0 {
        2
    } else if avg < 48.0 {
        3
    } else {
        4
    }
}

#[cfg(test)]
mod tests;
