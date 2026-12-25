// @author kongweiguang

//! Incremental brace and indentation folding with a compact visible-row projection.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::grammars::{GrammarError, SemanticToken, SyntaxProvider};
use crate::syntax::Language;

mod scan;
pub mod sticky;

pub use sticky::{FOLD_ANIMATION_MS, FoldAnimationState, FoldLevel, MAX_STICKY_SCOPES, StickyScope, StickyScopeIndex};

/// Reason a source range can be folded.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoldKind {
    /// A matched pair of braces encloses the range.
    Brace,
    /// A deeper indentation block encloses the range.
    Indentation,
}

/// One foldable physical-line interval and its persistent collapse choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldRegion {
    start_line: u64,
    end_line: u64,
    kind: FoldKind,
    collapsed: bool,
}

impl FoldRegion {
    /// Returns the line that remains visible as the fold control.
    #[must_use]
    pub const fn start_line(self) -> u64 {
        self.start_line
    }

    /// Returns the exclusive physical end of the folded block.
    #[must_use]
    pub const fn end_line(self) -> u64 {
        self.end_line
    }

    /// Returns the structural source used to discover this range.
    #[must_use]
    pub const fn kind(self) -> FoldKind {
        self.kind
    }

    /// Returns whether the interior lines are hidden.
    #[must_use]
    pub const fn is_collapsed(self) -> bool {
        self.collapsed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VisibleRun {
    physical_start: u64,
    physical_end: u64,
    display_start: u64,
}

/// Fold state plus an `O(log N)` compact mapping between display rows and physical lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoldingMap {
    line_count: u64,
    regions: Vec<FoldRegion>,
    visible_runs: Vec<VisibleRun>,
    display_rows: u64,
}

impl FoldingMap {
    /// Creates an unscanned map whose physical lines are all visible.
    #[must_use]
    pub fn new(line_count: u64) -> Self {
        let mut map = Self {
            line_count,
            regions: Vec::new(),
            visible_runs: Vec::new(),
            display_rows: line_count,
        };
        map.rebuild_projection();
        map
    }

    /// Discovers indentation blocks only when a language-aware token stream is unavailable.
    #[must_use]
    pub fn from_lines(lines: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let mut map = Self::new(0);
        let mut indent_stack: Vec<(u64, u32)> = Vec::new();
        let mut previous_nonblank: Option<(u64, u32)> = None;
        for (index, line) in lines.into_iter().enumerate() {
            let line = line.as_ref();
            let line_number = index as u64;
            map.line_count = line_number.saturating_add(1);
            let indent = indentation_columns(line);
            if line.trim().is_empty() {
                continue;
            }
            while indent_stack
                .last()
                .is_some_and(|(_, parent_indent)| indent <= *parent_indent)
            {
                if let Some((start, _)) = indent_stack.pop()
                    && line_number > start.saturating_add(1)
                {
                    map.regions.push(FoldRegion {
                        start_line: start,
                        end_line: line_number,
                        kind: FoldKind::Indentation,
                        collapsed: false,
                    });
                }
            }
            if let Some((parent_line, parent_indent)) = previous_nonblank
                && indent > parent_indent
            {
                indent_stack.push((parent_line, parent_indent));
            }
            previous_nonblank = Some((line_number, indent));
        }
        while let Some((start, _)) = indent_stack.pop() {
            if map.line_count > start.saturating_add(1) {
                map.regions.push(FoldRegion {
                    start_line: start,
                    end_line: map.line_count,
                    kind: FoldKind::Indentation,
                    collapsed: false,
                });
            }
        }
        map.regions
            .sort_by_key(|region| (region.start_line, region.end_line));
        map.regions.dedup_by(|left, right| {
            left.start_line == right.start_line && left.end_line == right.end_line
        });
        map.rebuild_projection();
        map
    }

    /// Builds structural folds from provider spans, ignoring braces inside strings and comments.
    pub fn from_provider(
        provider: &dyn SyntaxProvider,
        source: &str,
    ) -> Result<Self, GrammarError> {
        let tokens = provider.tokenize(source)?;
        Self::from_tokenized_source(source, &tokens)
    }

    /// Combines indentation fallback with brace pairs outside excluded semantic token spans.
    pub fn from_tokenized_source(
        source: &str,
        tokens: &[SemanticToken],
    ) -> Result<Self, GrammarError> {
        let mut map = Self::from_lines(source.split('\n'));
        let mut brace_stack = Vec::new();
        let mut token_index = 0_usize;
        let mut line_number = 0_u64;
        for (offset, character) in source.char_indices() {
            let byte_offset = u64::try_from(offset).map_err(|_| GrammarError::OffsetOverflow)?;
            while tokens
                .get(token_index)
                .is_some_and(|token| token.range().end <= byte_offset)
            {
                token_index = token_index.saturating_add(1);
            }
            let excluded = tokens.get(token_index).is_some_and(|token| {
                let range = token.range();
                range.start <= byte_offset
                    && byte_offset < range.end
                    && token.role().hides_structure()
            });
            if !excluded {
                if character == '{' {
                    brace_stack.push(line_number);
                } else if character == '}'
                    && let Some(start) = brace_stack.pop()
                    && line_number > start.saturating_add(1)
                {
                    map.regions.push(FoldRegion {
                        start_line: start,
                        end_line: line_number,
                        kind: FoldKind::Brace,
                        collapsed: false,
                    });
                }
            }
            if character == '\n' {
                line_number = line_number.saturating_add(1);
            }
        }
        while let Some(start) = brace_stack.pop() {
            if map.line_count > start.saturating_add(1) {
                map.regions.push(FoldRegion {
                    start_line: start,
                    end_line: map.line_count,
                    kind: FoldKind::Brace,
                    collapsed: false,
                });
            }
        }
        map.regions
            .sort_by_key(|region| (region.start_line, region.end_line, region.kind as u8));
        map.regions.dedup_by(|left, right| {
            left.start_line == right.start_line && left.end_line == right.end_line
        });
        map.rebuild_projection();
        Ok(map)
    }

    /// Returns the number of source physical lines.
    #[must_use]
    pub const fn physical_line_count(&self) -> u64 {
        self.line_count
    }

    /// Returns the number of visible display rows after collapsed ranges are removed.
    #[must_use]
    pub const fn display_row_count(&self) -> u64 {
        self.display_rows
    }

    /// Returns all known structural fold ranges in stable source order.
    #[must_use]
    pub fn regions(&self) -> &[FoldRegion] {
        &self.regions
    }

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

    /// Collapses a fold starting at the requested physical line.
    pub fn fold(&mut self, start_line: u64) -> bool {
        self.set_collapsed(start_line, true)
    }

    /// Expands a fold starting at the requested physical line.
    pub fn unfold(&mut self, start_line: u64) -> bool {
        self.set_collapsed(start_line, false)
    }

    /// Toggles a fold and returns its new collapsed state.
    pub fn toggle(&mut self, start_line: u64) -> Option<bool> {
        let region = self
            .regions
            .iter_mut()
            .find(|region| region.start_line == start_line)?;
        region.collapsed = !region.collapsed;
        let collapsed = region.collapsed;
        self.rebuild_projection();
        Some(collapsed)
    }

    /// Builds structural folds directly using `FastLexer`, ignoring `{`/`}` in strings, raw strings, and comments.
    #[must_use]
    pub fn from_source_with_language(source: &str, language: Option<Language>) -> Self {
        scan::from_source_with_language(source, language)
    }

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
        self.regions.iter().filter(|r| r.collapsed).map(|r| r.start_line()).collect()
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

    /// Returns the hidden interior line count when `start_line` is currently collapsed.
    #[must_use]
    pub fn collapsed_hidden_count(&self, start_line: u64) -> Option<u64> {
        self.regions
            .iter()
            .find(|r| r.start_line == start_line && r.collapsed)
            .map(|r| r.end_line.saturating_sub(r.start_line.saturating_add(1)))
    }

    /// Builds an `O(log N)` sticky-scope ancestor index over expanded regions.
    #[must_use]
    pub fn build_sticky_index(&self) -> StickyScopeIndex {
        StickyScopeIndex::from_regions(&self.regions)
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
    /// the cursor is never trapped inside a hidden range.
    pub fn apply_edit(&mut self, old_lines: Range<u64>, inserted_lines: u64, new_line_count: u64) {
        let removed = old_lines.end.saturating_sub(old_lines.start);
        let delta = i128::from(inserted_lines) - i128::from(removed);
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

    /// Sets a fold's state and rebuilds only the compact projection runs.
    fn set_collapsed(&mut self, start_line: u64, collapsed: bool) -> bool {
        let Some(region) = self
            .regions
            .iter_mut()
            .find(|region| region.start_line == start_line)
        else {
            return false;
        };
        if region.collapsed != collapsed {
            region.collapsed = collapsed;
            self.rebuild_projection();
        }
        true
    }

    /// Merges collapsed interiors into visible source runs without allocating per-line layout records.
    fn rebuild_projection(&mut self) {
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
    }
}

/// Counts leading spaces and tabs using a stable four-column tab stop.
fn indentation_columns(line: &str) -> u32 {
    let mut columns = 0_u32;
    for byte in line.bytes() {
        match byte {
            b' ' => columns = columns.saturating_add(1),
            b'\t' => columns = columns.saturating_add(4 - columns % 4),
            _ => break,
        }
    }
    columns
}

/// Applies a signed physical-line displacement with saturation at the document origin.
fn shift_line(line: u64, delta: i128) -> u64 {
    let shifted = i128::from(line).saturating_add(delta);
    shifted.clamp(0, i128::from(u64::MAX)) as u64
}

#[cfg(test)]
#[path = "folding/tests.rs"]
mod tests;
