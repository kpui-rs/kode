// @author kongweiguang
#![deny(unsafe_code)]

//! `RowX` shared pixel-boundary table for CJK wide cells, tabs, and soft-wrapped rows.

use kpui::types::text_span::compute_grapheme_boundaries;

/// Cell measurement and tab-stop configuration for `RowX` pixel mapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowMetrics {
    /// Width of one narrow (ASCII) monospace cell in logical pixels.
    pub cell_width_px: f64,
    /// Height of one visual row in logical pixels.
    pub line_height_px: f64,
    /// Tab stop width in narrow display columns (typically `4`).
    pub tab_width: usize,
    /// Optional soft-wrap column width (`None` disables wrapping).
    pub wrap_columns: Option<usize>,
}

impl Default for RowMetrics {
    /// Returns standard IDE monospace metrics (`8.4px` cell, `20px` row, 4-col tabs, no wrap).
    fn default() -> Self {
        Self {
            cell_width_px: 8.4,
            line_height_px: 20.0,
            tab_width: 4,
            wrap_columns: None,
        }
    }
}

/// One shaped grapheme cluster with byte bounds, wrapped visual row, and pixel span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowXCluster {
    /// Inclusive UTF-8 byte offset within the owning line.
    pub byte_start: usize,
    /// Exclusive UTF-8 byte offset within the owning line.
    pub byte_end: usize,
    /// Zero-based visual sub-row within this logical line (`0` when unwrapped).
    pub wrap_row: usize,
    /// Left edge in logical pixels relative to the line's text origin.
    pub x_start_px: f64,
    /// Right edge in logical pixels relative to the line's text origin.
    pub x_end_px: f64,
}

/// Computed pixel boundary table for one logical line (supporting CJK, Tab, and soft-wrap).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowXLayout {
    clusters: Vec<RowXCluster>,
    text_len: usize,
    wrap_row_count: usize,
    end_x_px: f64,
}

impl RowXLayout {
    /// Computes shared pixel boundaries for `line` under `metrics`.
    #[must_use]
    pub fn build(line: &str, metrics: RowMetrics) -> Self {
        let cell_w = sanitize_positive(metrics.cell_width_px, 8.0);
        let tab_w = metrics.tab_width.max(1);
        let wrap_cols = metrics.wrap_columns.filter(|&c| c > 0);
        let boundaries = compute_grapheme_boundaries(line);
        let mut clusters = Vec::with_capacity(boundaries.len().saturating_sub(1));
        let mut col = 0_usize;
        let mut wrap_row = 0_usize;

        for pair in boundaries.windows(2) {
            let byte_start = pair[0];
            let byte_end = pair[1];
            let slice = &line[byte_start..byte_end];
            let mut width = cluster_display_cells(slice, col, tab_w);
            if let Some(limit) = wrap_cols
                && col > 0
                && col.saturating_add(width) > limit
            {
                wrap_row += 1;
                col = 0;
                width = cluster_display_cells(slice, col, tab_w);
            }
            let x_start_px = col as f64 * cell_w;
            let x_end_px = col.saturating_add(width) as f64 * cell_w;
            clusters.push(RowXCluster {
                byte_start,
                byte_end,
                wrap_row,
                x_start_px,
                x_end_px,
            });
            col = col.saturating_add(width);
        }

        Self {
            clusters,
            text_len: line.len(),
            wrap_row_count: wrap_row + 1,
            end_x_px: col as f64 * cell_w,
        }
    }

    /// Returns all computed grapheme pixel clusters in ascending byte order.
    #[must_use]
    pub fn clusters(&self) -> &[RowXCluster] {
        &self.clusters
    }

    /// Returns the number of visual sub-rows occupied by this logical line.
    #[must_use]
    pub const fn wrap_row_count(&self) -> usize {
        self.wrap_row_count
    }

    /// Maps a visual sub-row and pixel `x` (relative to text origin) to a safe byte offset.
    ///
    /// Uses half-cell affinity: clicks in the left half snap before the cluster; clicks in
    /// the right half snap after it, matching Zed/VS Code/Winc hit-test feel.
    #[must_use]
    pub fn byte_at_x(&self, wrap_row: usize, x_px: f64) -> usize {
        let clamped_row = wrap_row.min(self.wrap_row_count.saturating_sub(1));
        if !x_px.is_finite() || x_px <= 0.0 {
            return self
                .clusters
                .iter()
                .find(|c| c.wrap_row == clamped_row)
                .map_or(0, |c| c.byte_start);
        }
        let mut last_in_row: Option<usize> = None;
        for cluster in &self.clusters {
            if cluster.wrap_row != clamped_row {
                continue;
            }
            last_in_row = Some(cluster.byte_end);
            if x_px < cluster.x_start_px {
                return cluster.byte_start;
            }
            if x_px <= cluster.x_end_px {
                let midpoint = (cluster.x_start_px + cluster.x_end_px) * 0.5;
                return if x_px <= midpoint {
                    cluster.byte_start
                } else {
                    cluster.byte_end
                };
            }
        }
        last_in_row.unwrap_or(self.text_len)
    }

    /// Maps a byte offset back to `(wrap_row, x_px)` for caret and selection rendering.
    #[must_use]
    pub fn position_at_byte(&self, byte_offset: usize) -> (usize, f64) {
        let target = byte_offset.min(self.text_len);
        for cluster in &self.clusters {
            if target <= cluster.byte_start {
                return (cluster.wrap_row, cluster.x_start_px);
            }
            if target < cluster.byte_end {
                let midpoint = (cluster.x_start_px + cluster.x_end_px) * 0.5;
                return (cluster.wrap_row, midpoint);
            }
            if target == cluster.byte_end {
                return (cluster.wrap_row, cluster.x_end_px);
            }
        }
        (self.wrap_row_count.saturating_sub(1), self.end_x_px)
    }
}

fn sanitize_positive(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn cluster_display_cells(slice: &str, col: usize, tab_width: usize) -> usize {
    if slice == "\t" {
        return tab_width - (col % tab_width);
    }
    if slice == "\r\n" || slice == "\n" || slice == "\r" {
        return 0;
    }
    if slice.chars().all(is_zero_width_char) {
        return 0;
    }
    if slice.chars().any(is_wide_char) {
        2
    } else {
        1
    }
}

const fn is_zero_width_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200B..=0x200D | 0xFE00..=0xFE0F
    )
}

const fn is_wide_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    )
}
