// @author kongweiguang
#![deny(unsafe_code)]

//! Compact visible-row projection and binary-search viewport range queries for [`FoldingMap`].

use std::ops::Range;

use super::{FoldRegion, FoldingMap, VisibleRun};

impl FoldingMap {
    /// Maps a visible display row to its physical source line in logarithmic time.
    #[must_use]
    pub fn physical_line(&self, display_row: u64) -> Option<u64> {
        if display_row >= self.display_rows {
            return None;
        }
        let index = self
            .visible_runs
            .partition_point(|run| run.display_start <= display_row);
        let run = self.visible_runs.get(index.checked_sub(1)?)?;
        let physical = run
            .physical_start
            .checked_add(display_row - run.display_start)?;
        (physical < run.physical_end).then_some(physical)
    }

    /// Maps a physical source line to its visible display row, returning `None` inside a collapsed block.
    #[must_use]
    pub fn display_row(&self, physical_line: u64) -> Option<u64> {
        let index = self
            .visible_runs
            .partition_point(|run| run.physical_start <= physical_line);
        let run = self.visible_runs.get(index.checked_sub(1)?)?;
        if physical_line >= run.physical_end {
            return None;
        }
        run.display_start
            .checked_add(physical_line - run.physical_start)
    }

    /// Reports whether `physical_line` is currently hidden inside a collapsed fold body.
    #[must_use]
    pub fn is_line_hidden(&self, physical_line: u64) -> bool {
        physical_line < self.line_count && self.display_row(physical_line).is_none()
    }

    /// Returns physical line ranges intersecting `display_range` using `O(log R + K)` binary search.
    #[must_use]
    pub fn visible_runs_in_display_range(&self, display_range: Range<u64>) -> Vec<Range<u64>> {
        if display_range.start >= display_range.end || display_range.start >= self.display_rows {
            return Vec::new();
        }
        let clamped_end = display_range.end.min(self.display_rows);
        let first_idx = self
            .visible_runs
            .partition_point(|run| run.display_start <= display_range.start)
            .saturating_sub(1);
        let mut out = Vec::new();
        for run in &self.visible_runs[first_idx..] {
            if run.display_start >= clamped_end {
                break;
            }
            let run_len = run.physical_end.saturating_sub(run.physical_start);
            let run_display_end = run.display_start.saturating_add(run_len);
            if run_display_end <= display_range.start {
                continue;
            }
            let start_off = display_range.start.saturating_sub(run.display_start);
            let end_off = clamped_end.min(run_display_end).saturating_sub(run.display_start);
            let phys_start = run.physical_start.saturating_add(start_off);
            let phys_end = run.physical_start.saturating_add(end_off);
            if phys_start < phys_end {
                out.push(phys_start..phys_end);
            }
        }
        out
    }

    /// Expands the visible physical lines falling inside `display_range` in display order.
    #[must_use]
    pub fn visible_physical_lines(&self, display_range: Range<u64>) -> Vec<u64> {
        let runs = self.visible_runs_in_display_range(display_range);
        let total = runs
            .iter()
            .map(|r| r.end.saturating_sub(r.start) as usize)
            .sum();
        let mut lines = Vec::with_capacity(total);
        for range in runs {
            lines.extend(range);
        }
        lines
    }

    /// Returns fold regions whose `start_line` falls within `line_range` via binary search.
    #[must_use]
    pub fn regions_in_line_range(&self, line_range: Range<u64>) -> &[FoldRegion] {
        if line_range.start >= line_range.end || self.regions.is_empty() {
            return &[];
        }
        let start = self
            .regions
            .partition_point(|region| region.start_line < line_range.start);
        let end = self
            .regions
            .partition_point(|region| region.start_line < line_range.end);
        &self.regions[start..end]
    }

    /// Merges collapsed interiors into visible source runs and invalidates the cached sticky index.
    pub(super) fn rebuild_projection(&mut self) {
        let mut hidden: Vec<(u64, u64)> = self
            .regions
            .iter()
            .filter(|region| region.collapsed)
            .filter_map(|region| {
                let start = region.start_line.saturating_add(1).min(self.line_count);
                let end = region.end_line.min(self.line_count);
                (start < end).then_some((start, end))
            })
            .collect();
        hidden.sort_unstable();
        let mut merged: Vec<(u64, u64)> = Vec::new();
        for (start, end) in hidden {
            if let Some(last) = merged.last_mut()
                && start <= last.1
            {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        self.visible_runs.clear();
        let mut physical = 0;
        let mut display = 0;
        for (start, end) in merged {
            if physical < start {
                self.visible_runs.push(VisibleRun {
                    physical_start: physical,
                    physical_end: start,
                    display_start: display,
                });
                display = display.saturating_add(start - physical);
            }
            physical = end;
        }
        if physical < self.line_count {
            self.visible_runs.push(VisibleRun {
                physical_start: physical,
                physical_end: self.line_count,
                display_start: display,
            });
            display = display.saturating_add(self.line_count - physical);
        }
        self.display_rows = display;
        self.invalidate_sticky_cache();
    }
}
