// @author kongweiguang

//! Bounded color-block minimap snapshots and precise pointer-to-document mapping.

pub mod tile_cache;

pub use tile_cache::{
    MAX_MINIMAP_TILES, MINIMAP_AUTO_HIDE_BELOW_W_PX, MINIMAP_LINE_HEIGHT_PX,
    MINIMAP_LINES_PER_TILE, MINIMAP_THROTTLE_MS, MINIMAP_TILE_POOL_MAX_BYTES, MINIMAP_WIDTH_PX,
    MinimapTile, MinimapTileCache, MinimapTileRow, OverviewRulerKind, OverviewRulerMark,
    OverviewRulerMarks, OverviewRulerMode, OverviewRulerRect, RULER_DIFF_LEFT_W, RULER_DIFF_LEFT_X,
    RULER_DIFF_RIGHT_W, RULER_DIFF_RIGHT_X, RULER_GIT_LANE_W, RULER_GIT_LANE_X, RULER_MARK_LANE_W,
    RULER_MARK_LANE_X, SCROLLBAR_HIT_PX, TileKey, should_show_minimap,
};

/// Maximum number of syntax samples retained by one minimap snapshot.
pub const DEFAULT_MINIMAP_BLOCK_LIMIT: usize = 512;

/// Coarse syntax category encoded in a minimap block.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MiniColor {
    /// No cached syntax data or an empty sample.
    #[default]
    Plain,
    /// A sampled line contains keywords or types.
    Code,
    /// A sampled line contains comments.
    Comment,
    /// A sampled line contains string literals.
    String,
    /// A sampled line contains numeric literals.
    Number,
}

/// One bounded minimap strip block covering a physical-line interval.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MiniBlock {
    first_line: u64,
    end_line: u64,
    color: MiniColor,
    density: u8,
}

impl MiniBlock {
    /// Returns the first physical line summarized by this block.
    #[must_use]
    pub const fn first_line(self) -> u64 {
        self.first_line
    }

    /// Returns the exclusive physical-line end of this block.
    #[must_use]
    pub const fn end_line(self) -> u64 {
        self.end_line
    }

    /// Returns the sampled syntax color category.
    #[must_use]
    pub const fn color(self) -> MiniColor {
        self.color
    }

    /// Returns the normalized line-density hint from `0` to `255`.
    #[must_use]
    pub const fn density(self) -> u8 {
        self.density
    }
}

/// Immutable, allocation-bounded overview of a large source document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MinimapSnapshot {
    line_count: u64,
    blocks: Vec<MiniBlock>,
}

impl MinimapSnapshot {
    /// Samples at most `max_blocks` evenly spaced lines and stores one compact color block per sample.
    #[must_use]
    pub fn build(
        line_count: u64,
        max_blocks: usize,
        mut sample: impl FnMut(u64) -> (MiniColor, u8),
    ) -> Self {
        let count = usize::try_from(line_count)
            .unwrap_or(usize::MAX)
            .min(max_blocks.max(1));
        let mut blocks = Vec::with_capacity(count);
        if line_count == 0 || count == 0 {
            return Self { line_count, blocks };
        }
        let divisor = count as u64;
        for index in 0..count {
            let first = (line_count.saturating_mul(index as u64)) / divisor;
            let end = (line_count.saturating_mul(index as u64 + 1) / divisor)
                .max(first + 1)
                .min(line_count);
            let representative = first.saturating_add((end - first) / 2).min(line_count - 1);
            let (color, density) = sample(representative);
            blocks.push(MiniBlock {
                first_line: first,
                end_line: end,
                color,
                density,
            });
        }
        Self { line_count, blocks }
    }

    /// Returns the number of physical source lines represented by this snapshot.
    #[must_use]
    pub const fn line_count(&self) -> u64 {
        self.line_count
    }

    /// Returns the bounded block slice used by the minimap renderer.
    #[must_use]
    pub fn blocks(&self) -> &[MiniBlock] {
        &self.blocks
    }

    /// Converts a pointer y coordinate to the nearest clamped physical line.
    #[must_use]
    pub fn pointer_to_line(&self, pointer_y: f64, strip_height: f64) -> Option<u64> {
        pointer_to_line(pointer_y, strip_height, self.line_count)
    }

    /// Converts a physical line to a document scroll offset while keeping its row visible.
    #[must_use]
    pub fn line_to_scroll_offset(
        &self,
        line: u64,
        row_height: f64,
        viewport_height: f64,
    ) -> Option<f64> {
        line_to_scroll_offset(line, self.line_count, row_height, viewport_height)
    }
}

/// Maps a finite pointer coordinate over a strip to a source row without integer narrowing.
#[must_use]
pub fn pointer_to_line(pointer_y: f64, strip_height: f64, line_count: u64) -> Option<u64> {
    if line_count == 0 || !pointer_y.is_finite() || !strip_height.is_finite() || strip_height <= 0.0
    {
        return None;
    }
    let ratio = (pointer_y / strip_height).clamp(0.0, 1.0);
    let row = (ratio * line_count as f64).floor() as u64;
    Some(row.min(line_count - 1))
}

/// Maps a physical row to a clamped vertical document offset for viewport scrolling.
#[must_use]
pub fn line_to_scroll_offset(
    line: u64,
    line_count: u64,
    row_height: f64,
    viewport_height: f64,
) -> Option<f64> {
    if line_count == 0
        || !row_height.is_finite()
        || row_height <= 0.0
        || !viewport_height.is_finite()
        || viewport_height < 0.0
    {
        return None;
    }
    let row = line.min(line_count - 1);
    Some((row as f64 * row_height - viewport_height * 0.5).max(0.0))
}
