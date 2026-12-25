// @author kongweiguang
#![deny(unsafe_code)]

//! Fold levels (`1..=7`), `O(log N)` sticky-scope ancestor index, and `160ms` ease-out fold animation.

use std::collections::BTreeMap;

use super::FoldRegion;

/// Maximum number of ancestor scope headers pinned simultaneously in sticky scroll.
pub const MAX_STICKY_SCOPES: usize = 4;
/// Duration of fold/unfold height and opacity easing in milliseconds.
pub const FOLD_ANIMATION_MS: f32 = 160.0;

/// Validated nesting fold level strictly within `1..=7`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FoldLevel(u8);

impl FoldLevel {
    /// Minimum supported fold nesting level.
    pub const MIN: u8 = 1;
    /// Maximum supported fold nesting level.
    pub const MAX: u8 = 7;

    /// Constructs a fold level if `level` lies inside `1..=7`.
    #[must_use]
    pub const fn new(level: u8) -> Option<Self> {
        if level >= Self::MIN && level <= Self::MAX {
            Some(Self(level))
        } else {
            None
        }
    }

    /// Returns the numeric level (`1..=7`).
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// One sticky scope header pinned above the viewport while scrolled inside its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickyScope {
    pub header_line: u64,
    pub end_line: u64,
    pub depth: u8,
}

/// Compact ancestor lookup index returning up to 4 enclosing scope headers in `O(log N)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StickyScopeIndex {
    scopes: Vec<StickyScope>,
    /// Running prefix maximum `end_line` enabling fast backwards skip during ancestor search.
    prefix_max_end: Vec<u64>,
}

impl StickyScopeIndex {
    /// Builds a sorted sticky-scope index from structural fold regions.
    #[must_use]
    pub fn from_regions(regions: &[FoldRegion]) -> Self {
        let mut sorted: Vec<FoldRegion> = regions
            .iter()
            .copied()
            .filter(|r| !r.is_collapsed() && r.end_line() > r.start_line().saturating_add(1))
            .collect();
        sorted.sort_by_key(|r| (r.start_line(), std::cmp::Reverse(r.end_line())));

        let mut stack: Vec<u64> = Vec::new();
        let mut scopes = Vec::with_capacity(sorted.len());
        let mut prefix_max_end = Vec::with_capacity(sorted.len());
        let mut running_max = 0_u64;
        for region in sorted {
            while stack.last().is_some_and(|&end| end <= region.start_line()) {
                stack.pop();
            }
            let depth = (stack.len() + 1).min(usize::from(FoldLevel::MAX)) as u8;
            stack.push(region.end_line());
            running_max = running_max.max(region.end_line());
            scopes.push(StickyScope {
                header_line: region.start_line(),
                end_line: region.end_line(),
                depth,
            });
            prefix_max_end.push(running_max);
        }
        Self {
            scopes,
            prefix_max_end,
        }
    }

    /// Returns up to `MAX_STICKY_SCOPES` (4) enclosing scope headers ordered outermost first.
    #[must_use]
    pub fn scopes_at(&self, scroll_line: u64) -> Vec<StickyScope> {
        if self.scopes.is_empty() || scroll_line == 0 {
            return Vec::new();
        }
        // Only scopes starting strictly above `scroll_line` can act as sticky headers.
        let end_idx = self.scopes.partition_point(|s| s.header_line < scroll_line);
        let mut found = Vec::with_capacity(MAX_STICKY_SCOPES);
        let mut idx = end_idx;
        let mut inner_header = scroll_line;
        while idx > 0 {
            idx -= 1;
            if self.prefix_max_end[idx] < scroll_line {
                break;
            }
            let scope = self.scopes[idx];
            if scope.end_line > scroll_line && scope.header_line < inner_header {
                found.push(scope);
                inner_header = scope.header_line;
                if found.len() >= MAX_STICKY_SCOPES {
                    // Keep outermost scopes when nesting exceeds four levels.
                    break;
                }
            }
        }
        found.reverse();
        found
    }

    /// Returns the total number of indexed open scopes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.scopes.len()
    }

    /// Returns whether no open scopes are indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.scopes.is_empty()
    }
}

/// Active ease-out animation progress entry for one toggling fold region.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ActiveFoldAnim {
    start_ms: f32,
    collapsing: bool,
}

/// Tracks `160ms` ease-out cubic fold/unfold transitions keyed by region start line.
#[derive(Clone, Debug, Default)]
pub struct FoldAnimationState {
    entries: BTreeMap<u64, ActiveFoldAnim>,
}

impl FoldAnimationState {
    /// Creates an empty animation tracker.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Starts or reverses a `160ms` transition at `start_line`.
    pub fn begin(&mut self, start_line: u64, collapsing: bool, now_ms: f32) {
        self.entries.insert(
            start_line,
            ActiveFoldAnim {
                start_ms: now_ms,
                collapsing,
            },
        );
    }

    /// Returns eased open fraction (`1.0` = expanded, `0.0` = collapsed) and `true` if still animating.
    #[must_use]
    pub fn sample(&self, start_line: u64, now_ms: f32, fallback_collapsed: bool) -> (f32, bool) {
        let Some(entry) = self.entries.get(&start_line) else {
            return (if fallback_collapsed { 0.0 } else { 1.0 }, false);
        };
        let t = ((now_ms - entry.start_ms) / FOLD_ANIMATION_MS).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let open_fraction = if entry.collapsing { 1.0 - eased } else { eased };
        (open_fraction, t < 1.0)
    }

    /// Drops completed transitions at or after `now_ms`.
    pub fn prune_finished(&mut self, now_ms: f32) {
        self.entries
            .retain(|_, entry| now_ms - entry.start_ms < FOLD_ANIMATION_MS);
    }

    /// Returns `true` when at least one fold animation is still in progress.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.entries.is_empty()
    }
}
