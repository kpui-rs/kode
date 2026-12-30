// @author kongweiguang

//! Incremental brace and indentation folding with a compact visible-row projection.

use std::sync::OnceLock;

use crate::grammars::{GrammarError, SemanticToken, SyntaxProvider};
use crate::syntax::Language;

mod edits;
mod projection;
mod scan;
pub mod sticky;

pub use sticky::{
    FOLD_ANIMATION_MS, FoldAnimationState, FoldLevel, MAX_STICKY_SCOPES, StickyScope,
    StickyScopeIndex,
};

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
pub(super) struct VisibleRun {
    pub(super) physical_start: u64,
    pub(super) physical_end: u64,
    pub(super) display_start: u64,
}

/// Fold state plus an `O(log N)` compact mapping between display rows and physical lines
/// and a lazily cached `StickyScopeIndex` invalidated strictly on structural or fold edits.
#[derive(Debug, Default)]
pub struct FoldingMap {
    line_count: u64,
    regions: Vec<FoldRegion>,
    visible_runs: Vec<VisibleRun>,
    display_rows: u64,
    revision: u64,
    sticky_cache: OnceLock<StickyScopeIndex>,
}

impl Clone for FoldingMap {
    fn clone(&self) -> Self {
        let sticky_cache = OnceLock::new();
        if let Some(cached) = self.sticky_cache.get() {
            let _ = sticky_cache.set(cached.clone());
        }
        Self {
            line_count: self.line_count,
            regions: self.regions.clone(),
            visible_runs: self.visible_runs.clone(),
            display_rows: self.display_rows,
            revision: self.revision,
            sticky_cache,
        }
    }
}

impl PartialEq for FoldingMap {
    fn eq(&self, other: &Self) -> bool {
        self.line_count == other.line_count
            && self.regions == other.regions
            && self.visible_runs == other.visible_runs
            && self.display_rows == other.display_rows
    }
}

impl Eq for FoldingMap {}

impl FoldingMap {
    /// Creates an unscanned map whose physical lines are all visible.
    #[must_use]
    pub fn new(line_count: u64) -> Self {
        let mut map = Self {
            line_count,
            regions: Vec::new(),
            visible_runs: Vec::new(),
            display_rows: line_count,
            revision: 0,
            sticky_cache: OnceLock::new(),
        };
        map.rebuild_projection();
        map
    }

    /// Discovers indentation blocks only when a language-aware token stream is unavailable.
    #[must_use]
    pub fn from_lines(lines: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let mut regions = Vec::new();
        let line_count = collect_indentation_regions(lines, &mut regions);
        Self::finalize_regions(line_count, regions)
    }

    /// Builds structural folds from provider spans, ignoring braces inside strings and comments.
    pub fn from_provider(
        provider: &dyn SyntaxProvider,
        source: &str,
    ) -> Result<Self, GrammarError> {
        let tokens = provider.tokenize(source)?;
        Self::from_tokenized_source(source, &tokens)
    }

    /// Combines indentation fallback with brace pairs outside excluded semantic token spans
    /// using a single sort, dedup, and projection rebuild pass.
    pub fn from_tokenized_source(
        source: &str,
        tokens: &[SemanticToken],
    ) -> Result<Self, GrammarError> {
        let mut regions = Vec::new();
        let line_count = collect_indentation_regions(source.split('\n'), &mut regions);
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
                    regions.push(FoldRegion {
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
            if line_count > start.saturating_add(1) {
                regions.push(FoldRegion {
                    start_line: start,
                    end_line: line_count,
                    kind: FoldKind::Brace,
                    collapsed: false,
                });
            }
        }
        Ok(Self::finalize_regions(line_count, regions))
    }

    /// Sorts regions so `Brace` wins over `Indentation` on identical spans, deduplicates once,
    /// and builds the compact visible-row projection in a single pass.
    fn finalize_regions(line_count: u64, mut regions: Vec<FoldRegion>) -> Self {
        regions.sort_by_key(|region| (region.start_line, region.end_line, region.kind as u8));
        regions.dedup_by(|left, right| {
            left.start_line == right.start_line && left.end_line == right.end_line
        });
        let mut map = Self {
            line_count,
            regions,
            visible_runs: Vec::new(),
            display_rows: line_count,
            revision: 0,
            sticky_cache: OnceLock::new(),
        };
        map.rebuild_projection();
        map
    }

    /// Builds structural folds directly using `FastLexer`, ignoring `{`/`}` in strings, raw strings, and comments.
    #[must_use]
    pub fn from_source_with_language(source: &str, language: Option<Language>) -> Self {
        scan::from_source_with_language(source, language)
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

    /// Returns the monotonic revision incremented whenever regions or fold states change.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns all known structural fold ranges in stable source order.
    #[must_use]
    pub fn regions(&self) -> &[FoldRegion] {
        &self.regions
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

    /// Returns the hidden interior line count when `start_line` is currently collapsed.
    #[must_use]
    pub fn collapsed_hidden_count(&self, start_line: u64) -> Option<u64> {
        self.regions
            .iter()
            .find(|r| r.start_line == start_line && r.collapsed)
            .map(|r| r.end_line.saturating_sub(r.start_line.saturating_add(1)))
    }

    /// Returns the lazily cached `StickyScopeIndex`, rebuilding only after fold or edit changes.
    #[must_use]
    pub fn sticky_index(&self) -> &StickyScopeIndex {
        self.sticky_cache
            .get_or_init(|| StickyScopeIndex::from_regions(&self.regions))
    }

    /// Queries up to `MAX_STICKY_SCOPES` enclosing scope headers using the cached index.
    #[must_use]
    pub fn sticky_scopes_at(&self, scroll_line: u64) -> Vec<StickyScope> {
        self.sticky_index().scopes_at(scroll_line)
    }

    /// Returns a cloned `O(log N)` sticky-scope ancestor index over expanded regions.
    #[must_use]
    pub fn build_sticky_index(&self) -> StickyScopeIndex {
        self.sticky_index().clone()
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

    /// Invalidates the cached sticky index and bumps the structural revision.
    pub(super) fn invalidate_sticky_cache(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.sticky_cache = OnceLock::new();
    }
}

/// Scans indentation blocks into `regions` and returns the total physical line count.
fn collect_indentation_regions(
    lines: impl IntoIterator<Item = impl AsRef<str>>,
    regions: &mut Vec<FoldRegion>,
) -> u64 {
    let mut line_count = 0_u64;
    let mut indent_stack: Vec<(u64, u32)> = Vec::new();
    let mut previous_nonblank: Option<(u64, u32)> = None;
    for (index, line) in lines.into_iter().enumerate() {
        let line = line.as_ref();
        let line_number = index as u64;
        line_count = line_number.saturating_add(1);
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
                regions.push(FoldRegion {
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
        if line_count > start.saturating_add(1) {
            regions.push(FoldRegion {
                start_line: start,
                end_line: line_count,
                kind: FoldKind::Indentation,
                collapsed: false,
            });
        }
    }
    line_count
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

#[cfg(test)]
#[path = "folding/tests.rs"]
mod tests;
