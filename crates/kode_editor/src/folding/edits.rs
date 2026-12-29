// @author kongweiguang
#![deny(unsafe_code)]

//! Fold mutations for edits, LSP range synchronization, and nesting-level collapse commands.

use std::collections::BTreeSet;
use std::ops::Range;

use super::{FoldKind, FoldLevel, FoldRegion, FoldingMap};

impl FoldingMap {
    /// Replaces regions with LSP `foldingRange` results while preserving collapsed anchor lines.
    pub fn apply_lsp_ranges(&mut self, ranges: impl IntoIterator<Item = (u64, u64)>) {
        let anchors = self.collapsed_anchor_lines();
        let mut next: Vec<FoldRegion> = ranges
            .into_iter()
            .filter_map(|(start, end)| {
                let clamped_end = end.min(self.line_count);
                (start < self.line_count && clamped_end > start.saturating_add(1)).then_some(
                    FoldRegion {
                        start_line: start,
                        end_line: clamped_end,
                        kind: FoldKind::Brace,
                        collapsed: anchors.contains(&start),
                    },
                )
            })
            .collect();
        next.sort_by_key(|r| (r.start_line, r.end_line));
        next.dedup_by(|l, r| l.start_line == r.start_line && l.end_line == r.end_line);
        self.regions = next;
        self.rebuild_projection();
    }

    /// Returns the set of currently collapsed anchor start lines.
    #[must_use]
    pub fn collapsed_anchor_lines(&self) -> BTreeSet<u64> {
        self.regions
            .iter()
            .filter(|r| r.collapsed)
            .map(|r| r.start_line())
            .collect()
    }

    /// Collapses every region whose nesting depth is at least `level` (`1..=7`).
    pub fn fold_level(&mut self, level: FoldLevel) {
        let target = level.get();
        let depths = self.compute_depths();
        for (region, depth) in self.regions.iter_mut().zip(depths) {
            region.collapsed = depth >= target;
        }
        self.rebuild_projection();
    }

    /// Collapses all discovered fold regions.
    pub fn fold_all(&mut self) {
        self.regions.iter_mut().for_each(|r| r.collapsed = true);
        self.rebuild_projection();
    }

    /// Expands all collapsed fold regions.
    pub fn unfold_all(&mut self) {
        self.regions.iter_mut().for_each(|r| r.collapsed = false);
        self.rebuild_projection();
    }

    /// Computes 1-based nesting depth clamped to `1..=7` for every region.
    fn compute_depths(&self) -> Vec<u8> {
        let mut stack: Vec<u64> = Vec::new();
        let mut depths = Vec::with_capacity(self.regions.len());
        for region in &self.regions {
            while stack.last().is_some_and(|&end| end <= region.start_line) {
                stack.pop();
            }
            let depth = (stack.len() + 1).min(usize::from(FoldLevel::MAX)) as u8;
            stack.push(region.end_line);
            depths.push(depth);
        }
        depths
    }

    /// Adjusts stored fold coordinates after a physical-line replacement while retaining valid collapse flags.
    ///
    /// Deleting across a collapsed block's outer header safely expands and clears the invalid anchor so
    /// the cursor is never trapped inside a hidden range. Same-line edits that change neither line
    /// count nor any region boundary return in `O(log R)` without invalidating `sticky_cache` or
    /// bumping `revision`.
    pub fn apply_edit(&mut self, old_lines: Range<u64>, inserted_lines: u64, new_line_count: u64) {
        let removed = old_lines.end.saturating_sub(old_lines.start);
        let delta = i128::from(inserted_lines) - i128::from(removed);
        if delta == 0 && new_line_count == self.line_count {
            // `regions` is sorted by `(start_line, end_line)`; any region with
            // `start_line >= old_lines.end` is strictly past the edit and unchanged.
            let end_idx = self
                .regions
                .partition_point(|region| region.start_line < old_lines.end);
            let mut changed = false;
            let mut idx = 0;
            while idx < end_idx {
                let region = &self.regions[idx];
                if region.end_line <= old_lines.start {
                    idx += 1;
                    continue;
                }
                let mut next = *region;
                if old_lines.start <= next.start_line && next.collapsed {
                    next.collapsed = false;
                }
                let keep = if old_lines.start <= next.start_line && old_lines.end >= next.end_line {
                    false
                } else {
                    next.start_line = next.start_line.min(old_lines.start);
                    next.end_line = next.end_line.max(old_lines.end).min(new_line_count);
                    next.start_line < new_line_count
                        && next.end_line > next.start_line.saturating_add(1)
                };
                if !keep || next != *region {
                    changed = true;
                    break;
                }
                idx += 1;
            }
            if !changed {
                return;
            }
        }
        self.regions.retain_mut(|region| {
            if region.end_line <= old_lines.start {
                return true;
            }
            if region.start_line >= old_lines.end {
                region.start_line = shift_line(region.start_line, delta);
                region.end_line = shift_line(region.end_line, delta);
                return region.end_line > region.start_line.saturating_add(1);
            }
            // Edit overlaps outer boundary: auto-expand to avoid trapping caret in hidden body.
            if old_lines.start <= region.start_line && region.collapsed {
                region.collapsed = false;
            }
            if old_lines.start <= region.start_line && old_lines.end >= region.end_line {
                return false;
            }
            region.start_line = region.start_line.min(old_lines.start);
            region.end_line = shift_line(region.end_line.max(old_lines.end), delta);
            region.start_line < new_line_count
                && region.end_line.min(new_line_count) > region.start_line.saturating_add(1)
        });
        self.line_count = new_line_count;
        for region in &mut self.regions {
            region.end_line = region.end_line.min(new_line_count);
        }
        self.rebuild_projection();
    }
}

/// Applies a signed physical-line displacement with saturation at the document origin.
fn shift_line(line: u64, delta: i128) -> u64 {
    let shifted = i128::from(line).saturating_add(delta);
    shifted.clamp(0, i128::from(u64::MAX)) as u64
}
