// @author kongweiguang
#![deny(unsafe_code)]

//! Document-wide tiled minimap LRU cache (`MAX_TILES = 8192`) and embedded dual-lane overview ruler.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::MiniColor;

/// Default minimap rail width in logical pixels (Kode v5).
pub const MINIMAP_WIDTH_PX: f32 = 84.0;
/// Editor widths strictly below this threshold automatically hide the minimap.
pub const MINIMAP_AUTO_HIDE_BELOW_W_PX: f32 = 480.0;
/// Number of physical source lines rasterized into one minimap tile.
pub const MINIMAP_LINES_PER_TILE: usize = 64;
/// Logical height of a single minimap line row in pixels.
pub const MINIMAP_LINE_HEIGHT_PX: f32 = 2.0;
/// Hard ceiling on retained minimap tiles across all open tabs.
pub const MAX_MINIMAP_TILES: usize = 8_192;
/// Hard memory cap for the minimap tile pool (`32 MiB`).
pub const MINIMAP_TILE_POOL_MAX_BYTES: usize = 32 * 1024 * 1024;
/// Minimum coalescing interval in milliseconds between background dirty tile rebuilds.
pub const MINIMAP_THROTTLE_MS: u64 = 120;

/// Scrollbar hit-track width containing the embedded overview ruler (`0..12px`).
pub const SCROLLBAR_HIT_PX: f32 = 12.0;
/// Editor overview ruler Git lane origin (`x = 1..4px`).
pub const RULER_GIT_LANE_X: f32 = 1.0;
/// Editor overview ruler Git lane width (`3.0px`).
pub const RULER_GIT_LANE_W: f32 = 3.0;
/// Editor overview ruler Mark lane origin (`x = 6..9px`).
pub const RULER_MARK_LANE_X: f32 = 6.0;
/// Editor overview ruler Mark lane width (`3.0px`).
pub const RULER_MARK_LANE_W: f32 = 3.0;
/// Diff overview ruler left lane origin (`x = 1..5px`).
pub const RULER_DIFF_LEFT_X: f32 = 1.0;
/// Diff overview ruler left lane width (`4.0px`).
pub const RULER_DIFF_LEFT_W: f32 = 4.0;
/// Diff overview ruler right lane origin (`x = 6..10px`).
pub const RULER_DIFF_RIGHT_X: f32 = 6.0;
/// Diff overview ruler right lane width (`4.0px`).
pub const RULER_DIFF_RIGHT_W: f32 = 4.0;

/// Returns whether the minimap should be visible for the given editor surface width.
#[must_use]
pub fn should_show_minimap(editor_width_px: f32) -> bool {
    editor_width_px.is_finite() && editor_width_px >= MINIMAP_AUTO_HIDE_BELOW_W_PX
}

/// Unique key addressing one 64-line minimap tile belonging to a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileKey {
    pub doc_id: u64,
    pub tile_idx: u64,
}

/// Compact per-line visual sample stored inside one 64-line minimap tile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MinimapTileRow {
    pub color: MiniColor,
    pub density: u8,
    pub changed: bool,
}

/// Cached 64-line minimap density tile keyed by `(doc_id, tile_idx)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MinimapTile {
    pub doc_rev: u64,
    pub rows: Vec<MinimapTileRow>,
}

impl MinimapTile {
    /// Returns the approximate heap byte footprint charged to the tile pool budget.
    #[must_use]
    pub fn byte_size(&self) -> usize {
        self.rows
            .len()
            .saturating_mul(size_of::<MinimapTileRow>())
            .saturating_add(size_of::<Self>())
    }
}

/// Throttled, LRU-evicting document-wide minimap tile pool bounded to `8,192` tiles / `32 MiB`.
#[derive(Clone, Debug)]
pub struct MinimapTileCache {
    tiles: BTreeMap<TileKey, MinimapTile>,
    lru_order: VecDeque<TileKey>,
    dirty: BTreeSet<TileKey>,
    total_bytes: usize,
    last_flush_ms: Option<u64>,
    max_tiles: usize,
    max_bytes: usize,
}

impl Default for MinimapTileCache {
    fn default() -> Self {
        Self::new()
    }
}

impl MinimapTileCache {
    /// Creates a tile pool enforcing the default `8,192`-tile and `32 MiB` limits.
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(MAX_MINIMAP_TILES, MINIMAP_TILE_POOL_MAX_BYTES)
    }

    /// Creates a tile pool with explicit bounds for deterministic eviction testing.
    #[must_use]
    pub fn with_limits(max_tiles: usize, max_bytes: usize) -> Self {
        Self {
            tiles: BTreeMap::new(),
            lru_order: VecDeque::new(),
            dirty: BTreeSet::new(),
            total_bytes: 0,
            last_flush_ms: None,
            max_tiles: max_tiles.max(1),
            max_bytes: max_bytes.max(size_of::<MinimapTile>()),
        }
    }

    /// Marks every tile overlapping `[start_line, end_line_exclusive)` as dirty.
    pub fn mark_dirty_lines(&mut self, doc_id: u64, start_line: u64, end_line_exclusive: u64) {
        if end_line_exclusive <= start_line {
            return;
        }
        let per_tile = MINIMAP_LINES_PER_TILE as u64;
        let first_tile = start_line / per_tile;
        let last_tile = end_line_exclusive.saturating_sub(1) / per_tile;
        for tile_idx in first_tile..=last_tile {
            self.dirty.insert(TileKey { doc_id, tile_idx });
        }
    }

    /// Inserts or replaces a rasterized tile and enforces LRU tile and byte budgets.
    pub fn insert_tile(&mut self, key: TileKey, tile: MinimapTile) {
        self.dirty.remove(&key);
        if let Some(old) = self.tiles.insert(key, tile) {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }
        if let Some(new_tile) = self.tiles.get(&key) {
            self.total_bytes = self.total_bytes.saturating_add(new_tile.byte_size());
        }
        self.touch_lru(key);
        self.evict_if_over_budget();
    }

    /// Flushes dirty tiles if `force` is set or the `120ms` throttle interval has elapsed.
    pub fn flush_dirty(
        &mut self,
        now_ms: u64,
        force: bool,
        mut rasterize: impl FnMut(TileKey) -> MinimapTile,
    ) -> usize {
        if self.dirty.is_empty() {
            return 0;
        }
        if !force
            && let Some(prev) = self.last_flush_ms
            && now_ms.saturating_sub(prev) < MINIMAP_THROTTLE_MS
        {
            return 0;
        }
        let keys: Vec<TileKey> = std::mem::take(&mut self.dirty).into_iter().collect();
        let count = keys.len();
        for key in keys {
            let tile = rasterize(key);
            self.insert_tile(key, tile);
        }
        self.last_flush_ms = Some(now_ms);
        count
    }

    /// Retrieves a cached tile and refreshes its LRU recency.
    pub fn get_tile(&mut self, doc_id: u64, tile_idx: u64) -> Option<&MinimapTile> {
        let key = TileKey { doc_id, tile_idx };
        if !self.tiles.contains_key(&key) {
            return None;
        }
        self.touch_lru(key);
        self.tiles.get(&key)
    }

    /// Reads a cached tile without mutating LRU order.
    #[must_use]
    pub fn peek_tile(&self, doc_id: u64, tile_idx: u64) -> Option<&MinimapTile> {
        self.tiles.get(&TileKey { doc_id, tile_idx })
    }

    /// Removes all cached and dirty tiles belonging to `doc_id`.
    pub fn evict_doc(&mut self, doc_id: u64) {
        self.dirty.retain(|k| k.doc_id != doc_id);
        let removed_keys: Vec<TileKey> = self
            .tiles
            .keys()
            .copied()
            .filter(|k| k.doc_id == doc_id)
            .collect();
        for key in removed_keys {
            if let Some(tile) = self.tiles.remove(&key) {
                self.total_bytes = self.total_bytes.saturating_sub(tile.byte_size());
            }
        }
        self.lru_order.retain(|k| k.doc_id != doc_id);
    }

    /// Returns the number of cached tiles across all documents.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// Returns the number of tiles awaiting throttled rebuild.
    #[must_use]
    pub fn dirty_count(&self) -> usize {
        self.dirty.len()
    }

    /// Returns total bytes currently held in the tile pool.
    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    fn touch_lru(&mut self, key: TileKey) {
        if let Some(pos) = self.lru_order.iter().position(|k| *k == key) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(key);
    }

    fn evict_if_over_budget(&mut self) {
        while self.tiles.len() > self.max_tiles || self.total_bytes > self.max_bytes {
            let Some(oldest) = self.lru_order.pop_front() else {
                break;
            };
            if let Some(tile) = self.tiles.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(tile.byte_size());
            }
        }
    }
}

/// Overview ruler layout mode determining exact horizontal lane bounds inside `0..12px`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverviewRulerMode {
    #[default]
    Editor,
    Diff,
}

/// Semantic category for one tick rendered inside the embedded overview ruler.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverviewRulerKind {
    GitAdd,
    GitMod,
    GitDel,
    Error,
    Warning,
    SearchHit,
    Selection,
    Bookmark,
}

impl OverviewRulerKind {
    /// Returns the draw-order priority (higher values paint on top of lower ones).
    #[must_use]
    pub const fn priority(self) -> u8 {
        match self {
            Self::Bookmark => 1,
            Self::Selection => 2,
            Self::SearchHit => 3,
            Self::Warning => 4,
            Self::Error => 5,
            Self::GitAdd | Self::GitMod | Self::GitDel => 3,
        }
    }

    /// Returns the tick height in logical pixels.
    #[must_use]
    pub const fn height_px(self) -> f32 {
        match self {
            Self::Selection => 1.0,
            _ => 2.0,
        }
    }

    /// Returns whether this marker belongs in the left Git lane.
    #[must_use]
    pub const fn is_git_lane(self) -> bool {
        matches!(self, Self::GitAdd | Self::GitMod | Self::GitDel)
    }
}

/// Logical document marker aggregated by `OverviewRulerMarks`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverviewRulerMark {
    pub line: u64,
    pub kind: OverviewRulerKind,
}

/// Positioned overview ruler rectangle strictly contained inside `0..12px` track width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverviewRulerRect {
    pub x_px: f32,
    pub y_px: f32,
    pub w_px: f32,
    pub h_px: f32,
    pub kind: OverviewRulerKind,
    pub priority: u8,
}

/// Dual-lane overview ruler aggregator enforcing zero overflow past `SCROLLBAR_HIT = 12.0px`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverviewRulerMarks {
    marks: Vec<OverviewRulerMark>,
}

impl OverviewRulerMarks {
    /// Creates an empty overview ruler mark set.
    #[must_use]
    pub const fn new() -> Self {
        Self { marks: Vec::new() }
    }

    /// Appends one document marker at 0-based physical `line`.
    pub fn push(&mut self, line: u64, kind: OverviewRulerKind) {
        self.marks.push(OverviewRulerMark { line, kind });
    }

    /// Clears all accumulated markers.
    pub fn clear(&mut self) {
        self.marks.clear();
    }

    /// Projects all marks into track-local rectangles strictly contained inside `0..=12.0px`.
    #[must_use]
    pub fn layout(
        &self,
        total_lines: u64,
        track_height_px: f32,
        mode: OverviewRulerMode,
    ) -> Vec<OverviewRulerRect> {
        if total_lines == 0 || !track_height_px.is_finite() || track_height_px <= 0.0 {
            return Vec::new();
        }
        let denom = total_lines.max(1) as f32;
        let mut rects: Vec<OverviewRulerRect> = self
            .marks
            .iter()
            .map(|mark| {
                let (raw_x, raw_w) = match (mode, mark.kind.is_git_lane()) {
                    (OverviewRulerMode::Editor, true) => (RULER_GIT_LANE_X, RULER_GIT_LANE_W),
                    (OverviewRulerMode::Editor, false) => (RULER_MARK_LANE_X, RULER_MARK_LANE_W),
                    (OverviewRulerMode::Diff, true) => (RULER_DIFF_LEFT_X, RULER_DIFF_LEFT_W),
                    (OverviewRulerMode::Diff, false) => (RULER_DIFF_RIGHT_X, RULER_DIFF_RIGHT_W),
                };
                let x_px = raw_x.clamp(0.0, SCROLLBAR_HIT_PX);
                let w_px = raw_w.min((SCROLLBAR_HIT_PX - x_px).max(0.0));
                let h_px = mark.kind.height_px().min(track_height_px);
                let clamped_line = mark.line.min(total_lines - 1) as f32;
                let y_px = ((clamped_line / denom) * track_height_px)
                    .clamp(0.0, (track_height_px - h_px).max(0.0));
                OverviewRulerRect {
                    x_px,
                    y_px,
                    w_px,
                    h_px,
                    kind: mark.kind,
                    priority: mark.kind.priority(),
                }
            })
            .collect();
        rects.sort_by_key(|r| r.priority);
        rects
    }
}
