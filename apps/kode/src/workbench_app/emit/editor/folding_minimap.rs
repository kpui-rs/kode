// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded code-folding detection, indent guides, and density minimap projection.

mod indent_guides;
mod minimap_ui;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

#[allow(unused_imports, reason = "Active indent guide API exported for editor emission")]
pub(crate) use self::indent_guides::{IndentGuide, compute_indent_guides, indent_guide_columns};
pub(crate) use self::minimap_ui::{MinimapBandStyles, emit_minimap_bands, snapshot_to_bands};

/// Hard cap on detected foldable regions to keep rendering and toggling strictly bounded.
pub(crate) const MAX_FOLD_RANGES: usize = 512;
/// Hard cap on lines scanned when detecting fold ranges from a buffer slice.
pub(crate) const MAX_FOLD_SCAN_LINES: usize = 10_000;
/// Safety ceiling on minimap bands accepted from callers.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by legacy local band helper tests"))]
const MAX_MINIMAP_BANDS_CAP: usize = 256;

/// Zero-based inclusive line range representing one foldable block (`end_line > start_line`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FoldRange {
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
}

/// Detects bounded brace-delimited fold ranges, falling back to indentation blocks when absent.
#[must_use]
pub(crate) fn detect_fold_ranges(lines: &[&str]) -> Vec<FoldRange> {
    let bounded = &lines[..lines.len().min(MAX_FOLD_SCAN_LINES)];
    let mut ranges = detect_brace_ranges(bounded);
    if ranges.is_empty() {
        ranges = detect_indent_ranges(bounded);
    }
    normalize_ranges(ranges)
}

/// Scans `{` / `}` nesting while ignoring braces inside strings, raw strings (`r#"..."#`), and comments.
fn detect_brace_ranges(lines: &[&str]) -> Vec<FoldRange> {
    let mut stack: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    let mut in_block_comment = false;
    let mut raw_hashes: Option<usize> = None;
    for (line_idx, line) in lines.iter().enumerate() {
        let bytes = line.as_bytes();
        let mut idx = 0_usize;
        let mut string_quote: Option<u8> = None;
        while idx < bytes.len() {
            let b = bytes[idx];
            if in_block_comment {
                if b == b'*' && bytes.get(idx + 1) == Some(&b'/') {
                    in_block_comment = false;
                    idx += 2;
                    continue;
                }
                idx += 1;
                continue;
            }
            if let Some(hashes) = raw_hashes {
                if b == b'"'
                    && (0..hashes).all(|off| bytes.get(idx + 1 + off) == Some(&b'#'))
                {
                    raw_hashes = None;
                    idx += 1 + hashes;
                    continue;
                }
                idx += 1;
                continue;
            }
            if let Some(q) = string_quote {
                if b == b'\\' {
                    idx += 2;
                    continue;
                }
                if b == q {
                    string_quote = None;
                }
                idx += 1;
                continue;
            }
            if b == b'/' && bytes.get(idx + 1) == Some(&b'/') {
                break;
            }
            if b == b'/' && bytes.get(idx + 1) == Some(&b'*') {
                in_block_comment = true;
                idx += 2;
                continue;
            }
            if (b == b'r' || b == b'b')
                && let Some((end_idx, hashes)) = parse_raw_string_opener(bytes, idx)
            {
                raw_hashes = Some(hashes);
                idx = end_idx;
                continue;
            }
            if b == b'"' || b == b'\'' {
                string_quote = Some(b);
                idx += 1;
                continue;
            }
            if b == b'{' {
                stack.push(line_idx);
            } else if b == b'}'
                && let Some(start_line) = stack.pop()
                && line_idx > start_line
            {
                out.push(FoldRange {
                    start_line,
                    end_line: line_idx,
                });
            }
            idx += 1;
        }
    }
    out
}

/// Detects Rust raw string openers (`r"..."`, `r#"..."#`, `br#"..."#`, `rb#"..."#`).
fn parse_raw_string_opener(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let mut cursor = start;
    if bytes.get(cursor..cursor + 2) == Some(b"br")
        || bytes.get(cursor..cursor + 2) == Some(b"rb")
    {
        cursor += 2;
    } else if bytes.get(cursor) == Some(&b'r') {
        cursor += 1;
    } else {
        return None;
    }
    let hash_start = cursor;
    while bytes.get(cursor) == Some(&b'#') {
        cursor += 1;
    }
    if bytes.get(cursor) == Some(&b'"') {
        Some((cursor + 1, cursor - hash_start))
    } else {
        None
    }
}

/// Detects multi-line indentation blocks for brace-free languages such as Python or YAML.
fn detect_indent_ranges(lines: &[&str]) -> Vec<FoldRange> {
    let mut out = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut last_non_blank = 0_usize;
    for (line_idx, line) in lines.iter().enumerate() {
        let Some(indent) = non_blank_indent(line, 4) else {
            continue;
        };
        while let Some(&(open_indent, start_line)) = stack.last() {
            if indent <= open_indent {
                stack.pop();
                if last_non_blank > start_line {
                    out.push(FoldRange {
                        start_line,
                        end_line: last_non_blank,
                    });
                }
            } else {
                break;
            }
        }
        if should_open_indent_block(line, indent, lines, line_idx) {
            stack.push((indent, line_idx));
        }
        last_non_blank = line_idx;
    }
    while let Some((_, start_line)) = stack.pop() {
        if last_non_blank > start_line {
            out.push(FoldRange {
                start_line,
                end_line: last_non_blank,
            });
        }
    }
    out
}

/// Checks whether the next non-blank line is strictly more indented than `indent`.
fn should_open_indent_block(line: &str, indent: usize, lines: &[&str], idx: usize) -> bool {
    let _ = line;
    for next in &lines[idx + 1..] {
        if let Some(next_indent) = non_blank_indent(next, 4) {
            return next_indent > indent;
        }
    }
    false
}

/// Sorts ranges, keeps the widest range per start line, and enforces `MAX_FOLD_RANGES`.
fn normalize_ranges(mut ranges: Vec<FoldRange>) -> Vec<FoldRange> {
    ranges.sort_by_key(|r| (r.start_line, Reverse(r.end_line)));
    ranges.dedup_by_key(|r| r.start_line);
    ranges.truncate(MAX_FOLD_RANGES);
    ranges
}

/// Tracks collapsed fold headers and caches range end lines for O(k) hidden-line queries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FoldState {
    collapsed: BTreeSet<usize>,
    ranges_by_start: BTreeMap<usize, usize>,
}

impl FoldState {
    /// Creates an expanded folding state with no collapsed regions.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Refreshes cached range bounds and drops collapsed keys that no longer exist.
    #[cfg(test)]
    pub(crate) fn sync_ranges(&mut self, ranges: &[FoldRange]) {
        self.ranges_by_start.clear();
        for range in ranges.iter().take(MAX_FOLD_RANGES) {
            if range.end_line > range.start_line {
                self.ranges_by_start
                    .insert(range.start_line, range.end_line);
            }
        }
        self.collapsed
            .retain(|start| self.ranges_by_start.contains_key(start));
    }

    /// Merges visible-window fold ranges while preserving collapsed headers scrolled out of view.
    pub(crate) fn sync_visible_ranges(
        &mut self,
        ranges: &[FoldRange],
        vis_start: usize,
        vis_end: usize,
    ) {
        self.ranges_by_start.retain(|&start, end| {
            (*end > start || self.collapsed.contains(&start))
                && (start < vis_start || start > vis_end)
        });
        for range in ranges.iter().take(MAX_FOLD_RANGES) {
            if range.end_line > range.start_line {
                self.ranges_by_start
                    .insert(range.start_line, range.end_line);
            }
        }
        self.collapsed.retain(|&start| {
            start < vis_start || start > vis_end || self.ranges_by_start.contains_key(&start)
        });
    }

    /// Toggles the collapsed state of `start_line`, returning `true` if now collapsed.
    #[cfg(test)]
    pub(crate) fn toggle(&mut self, start_line: usize) -> bool {
        if self.collapsed.remove(&start_line) {
            false
        } else {
            self.collapsed.insert(start_line);
            true
        }
    }

    /// Toggles a fold range while recording `end_line` so scrolled-out collapsed blocks stay hidden.
    pub(crate) fn toggle_range(&mut self, start_line: usize, end_line: usize) -> bool {
        if self.collapsed.remove(&start_line) {
            false
        } else {
            if end_line > start_line {
                self.ranges_by_start.insert(start_line, end_line);
            }
            self.collapsed.insert(start_line);
            true
        }
    }

    /// Syncs `ranges` before toggling `start_line` so `is_line_hidden` stays immediately accurate.
    #[cfg(test)]
    pub(crate) fn toggle_with_ranges(&mut self, start_line: usize, ranges: &[FoldRange]) -> bool {
        self.sync_ranges(ranges);
        if !self.ranges_by_start.contains_key(&start_line) {
            return false;
        }
        self.toggle(start_line)
    }

    /// Collapses every valid fold range in `ranges`.
    #[cfg(test)]
    pub(crate) fn collapse_all(&mut self, ranges: &[FoldRange]) {
        self.sync_ranges(ranges);
        for start in self.ranges_by_start.keys().copied() {
            self.collapsed.insert(start);
        }
    }

    /// Expands all collapsed regions immediately.
    #[cfg(test)]
    pub(crate) fn expand_all(&mut self) {
        self.collapsed.clear();
    }

    /// Replaces cached ranges and collapsed anchors directly from a `FoldingMap` sync (`FD-03`).
    pub(crate) fn sync_from_ranges_and_anchors(
        &mut self,
        ranges: &[FoldRange],
        collapsed_anchors: &BTreeSet<usize>,
    ) {
        self.ranges_by_start.clear();
        for range in ranges.iter().take(MAX_FOLD_RANGES) {
            if range.end_line > range.start_line {
                self.ranges_by_start
                    .insert(range.start_line, range.end_line);
            }
        }
        self.collapsed.clear();
        for &anchor in collapsed_anchors {
            if self.ranges_by_start.contains_key(&anchor) {
                self.collapsed.insert(anchor);
            }
        }
    }

    /// Returns whether `start_line` is currently collapsed.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_collapsed(&self, start_line: usize) -> bool {
        self.collapsed.contains(&start_line)
    }

    /// Returns whether `line_idx` falls inside the hidden body `(start_line + 1)..=end_line`.
    #[must_use]
    pub(crate) fn is_line_hidden(&self, line_idx: usize) -> bool {
        for &start in &self.collapsed {
            if start >= line_idx {
                break;
            }
            if let Some(&end) = self.ranges_by_start.get(&start)
                && line_idx <= end
            {
                return true;
            }
        }
        false
    }

    /// Returns `Some(true)` for a collapsed chevron (`>`), `Some(false)` for expanded (`v`).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn chevron_for(&self, line_idx: usize, ranges: &[FoldRange]) -> Option<bool> {
        ranges
            .iter()
            .any(|range| range.start_line == line_idx && range.end_line > range.start_line)
            .then(|| self.collapsed.contains(&line_idx))
    }

    /// Returns `Some((collapsed, end_line))` when `line_idx` starts a valid foldable range.
    #[must_use]
    pub(crate) fn chevron_range_for(
        &self,
        line_idx: usize,
        ranges: &[FoldRange],
    ) -> Option<(bool, usize)> {
        ranges
            .iter()
            .find(|range| range.start_line == line_idx && range.end_line > range.start_line)
            .map(|range| (self.collapsed.contains(&line_idx), range.end_line))
    }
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
#[cfg_attr(not(test), allow(dead_code, reason = "Retained helper superseded by document-wide MinimapSnapshot"))]
#[must_use]
pub(crate) fn build_minimap_bands(lines: &[&str], max_bands: usize) -> Vec<MinimapBand> {
    build_minimap_bands_with_changes(lines, &BTreeSet::new(), max_bands)
}

/// Projects `lines` into density bands while marking bands intersecting `changed_lines`.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained helper superseded by document-wide MinimapSnapshot"))]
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
#[cfg_attr(not(test), allow(dead_code, reason = "Wired once interactive minimap pointer scrubbing is hooked"))]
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
