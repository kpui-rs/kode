// @author kongweiguang

//! Shaped grapheme-cluster byte and display-cell geometry shared by editor view paths.
//!
//! Cluster boundaries come from `kpui::types::text_span::compute_grapheme_boundaries`
//! (Unicode 16 UAX #29), so CRLF, Emoji ZWJ sequences, combining marks, regional
//! indicator pairs, and `BiDi` control embeddings are never split. Display widths
//! follow editor cell semantics: CJK/emoji wide cells, four-column tab stops, and
//! zero-width combining clusters.

use kpui::types::text_span::compute_grapheme_boundaries;

/// One shaped grapheme cluster with byte range and display-cell span.
#[derive(Clone, Copy, Debug, Default)]
struct Cluster {
    byte_start: usize,
    byte_end: usize,
    column_start: u64,
    column_end: u64,
}

/// Bounded geometry for one UTF-8 window, with byte-safe grapheme-cluster boundaries.
#[derive(Clone, Debug, Default)]
pub(in crate::view) struct LineGeometry {
    clusters: Vec<Cluster>,
    text_len: usize,
    end_column: u64,
}

impl LineGeometry {
    /// Shapes one visible UTF-8 window into display cells using four-column tab stops.
    ///
    /// `start_column` seeds the display column so a window sliced from the middle of a
    /// huge logical line keeps correct tab-stop alignment relative to the line origin.
    pub(in crate::view) fn new(text: &str, start_column: u64) -> Self {
        let boundaries = compute_grapheme_boundaries(text);
        let mut clusters = Vec::with_capacity(boundaries.len().saturating_sub(1));
        let mut column = start_column;
        for pair in boundaries.windows(2) {
            let byte_start = pair[0];
            let byte_end = pair[1];
            let slice = &text[byte_start..byte_end];
            let width = cluster_width(slice, column);
            clusters.push(Cluster {
                byte_start,
                byte_end,
                column_start: column,
                column_end: column.saturating_add(width),
            });
            column = column.saturating_add(width);
        }
        Self {
            clusters,
            text_len: text.len(),
            end_column: column,
        }
    }

    /// Returns the complete-window byte length.
    pub(in crate::view) const fn text_len(&self) -> usize {
        self.text_len
    }

    /// Returns the display column after the final grapheme cluster.
    pub(in crate::view) const fn end_column(&self) -> u64 {
        self.end_column
    }

    /// Snaps an interior byte offset to a complete grapheme-cluster boundary.
    pub(in crate::view) fn snap_byte(&self, byte: usize, forward: bool) -> usize {
        let target = byte.min(self.text_len);
        for cluster in &self.clusters {
            if target <= cluster.byte_start {
                return cluster.byte_start;
            }
            if target < cluster.byte_end {
                return if forward {
                    cluster.byte_end
                } else {
                    cluster.byte_start
                };
            }
            if target == cluster.byte_end {
                return target;
            }
        }
        self.text_len
    }

    /// Maps a byte offset to its shaped display column with explicit cluster affinity.
    pub(in crate::view) fn column_at_byte(&self, byte: usize, forward: bool) -> u64 {
        let target = byte.min(self.text_len);
        for cluster in &self.clusters {
            if target <= cluster.byte_start {
                return cluster.column_start;
            }
            if target < cluster.byte_end {
                return if forward {
                    cluster.column_end
                } else {
                    cluster.column_start
                };
            }
            if target == cluster.byte_end {
                return cluster.column_end;
            }
        }
        self.end_column
    }

    /// Maps a shaped display column to a byte boundary without splitting a grapheme cluster.
    pub(in crate::view) fn byte_at_column(&self, column: u64, forward: bool) -> usize {
        for cluster in &self.clusters {
            if column <= cluster.column_start {
                return cluster.byte_start;
            }
            if column < cluster.column_end {
                return if forward {
                    cluster.byte_end
                } else {
                    cluster.byte_start
                };
            }
            if column == cluster.column_end {
                return cluster.byte_end;
            }
        }
        self.text_len
    }

    /// Continues wrap measurement from one bounded fragment into the next.
    pub(in crate::view) fn wrap_breaks_after(
        &self,
        columns: u64,
        initial_fill: u64,
    ) -> (Vec<u64>, u64) {
        let limit = columns.max(1);
        let mut breaks = Vec::new();
        let mut row_fill = initial_fill.min(limit);
        for cluster in &self.clusters {
            let width = cluster.column_end.saturating_sub(cluster.column_start);
            if row_fill > 0 && row_fill.saturating_add(width) > limit {
                breaks.push(cluster.byte_start as u64);
                row_fill = 0;
            }
            row_fill = row_fill.saturating_add(width);
        }
        (breaks, row_fill)
    }
}

/// Computes the display-cell width of one grapheme cluster at the given start column.
fn cluster_width(slice: &str, column: u64) -> u64 {
    if slice.is_empty() {
        return 0;
    }
    let first_char = slice.chars().next();
    if first_char == Some('\t') {
        return 4 - column % 4;
    }
    // Control characters (CR, LF, etc.) occupy no display cell.
    if first_char.is_some_and(|ch| ch.is_control()) {
        return 0;
    }
    // A cluster of only combining marks or ZWJ has no base cell.
    let has_base = slice.chars().any(|ch| !is_extend(ch) && ch != '\u{200d}');
    if !has_base {
        return 0;
    }
    if slice.chars().any(is_wide) { 2 } else { 1 }
}

fn is_extend(character: char) -> bool {
    let value = character as u32;
    matches!(
        value,
        0x0300..=0x036f
            | 0x1ab0..=0x1aff
            | 0x1dc0..=0x1dff
            | 0x20d0..=0x20ff
            | 0xfe00..=0xfe0f
            | 0xfe20..=0xfe2f
            | 0xe0020..=0xe007f
            | 0xe0100..=0xe01ef
            | 0x1f3fb..=0x1f3ff
    )
}

fn is_wide(character: char) -> bool {
    let value = character as u32;
    matches!(
        value,
        0x1100..=0x115f
            | 0x231a..=0x231b
            | 0x2329..=0x232a
            | 0x23e9..=0x23ec
            | 0x23f0..=0x23f0
            | 0x23f3..=0x23f3
            | 0x25fd..=0x25fe
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267f..=0x267f
            | 0x2693..=0x2693
            | 0x26a1..=0x26a1
            | 0x26aa..=0x26ab
            | 0x26bd..=0x26be
            | 0x26c4..=0x26c5
            | 0x26ce..=0x26ce
            | 0x26d4..=0x26d4
            | 0x26ea..=0x26ea
            | 0x26f2..=0x26f3
            | 0x26f5..=0x26f5
            | 0x26fa..=0x26fa
            | 0x26fd..=0x26fd
            | 0x2705..=0x2705
            | 0x270a..=0x270b
            | 0x2728..=0x2728
            | 0x274c..=0x274c
            | 0x274e..=0x274e
            | 0x2753..=0x2755
            | 0x2757..=0x2757
            | 0x2795..=0x2797
            | 0x27b0..=0x27b0
            | 0x27bf..=0x27bf
            | 0x2e80..=0xa4cf
            | 0xac00..=0xd7a3
            | 0xf900..=0xfaff
            | 0xfe10..=0xfe19
            | 0xfe30..=0xfe6f
            | 0xff01..=0xff60
            | 0xffe0..=0xffe6
            | 0x1f000..=0x1faff
            | 0x20000..=0x3fffd
    )
}

#[cfg(test)]
mod tests {
    use super::LineGeometry;

    /// Keeps ASCII, CJK, marks, joined emoji, CRLF, and tabs on shaped cell boundaries.
    #[test]
    fn shaped_geometry_round_trips_supported_graphemes() {
        let samples: [(&str, Vec<usize>, u64); 6] = [
            ("abc", vec![0, 1, 2, 3], 3),
            ("中", vec![0, 3], 2),
            ("e\u{301}", vec![0, 3], 1),
            ("👩\u{200d}💻", vec![0, 11], 2),
            ("a\tb", vec![0, 1, 2, 3], 5),
            ("\r\n", vec![0, 2], 0),
        ];
        for (text, boundaries, width) in samples {
            let geometry = LineGeometry::new(text, 0);
            assert_eq!(geometry.end_column(), width, "{text:?}");
            for boundary in boundaries {
                assert_eq!(geometry.snap_byte(boundary, false), boundary, "{text:?}");
            }
        }
        let combining = LineGeometry::new("e\u{301}", 0);
        assert_eq!(combining.snap_byte(1, false), 0);
        assert_eq!(combining.snap_byte(1, true), 3);
    }

    /// Verifies CRLF is one cluster and ZWJ emoji is one cluster with correct widths.
    #[test]
    fn crlf_and_zwj_are_single_clusters() {
        let crlf = LineGeometry::new("a\r\nb", 0);
        assert_eq!(crlf.snap_byte(2, false), 1);
        assert_eq!(crlf.snap_byte(2, true), 3);

        let zwj = LineGeometry::new("👩\u{200d}💻x", 0);
        assert_eq!(zwj.snap_byte(5, false), 0);
        assert_eq!(zwj.snap_byte(5, true), 11);
        assert_eq!(zwj.end_column(), 3);
    }

    /// Confirms soft-wrap breaks fall on grapheme boundaries across bounded fragments.
    #[test]
    fn soft_wrap_breaks_respect_grapheme_boundaries() {
        // Clusters: a(0..1,w1) b(1..2,w1) CJK(2..5,w2) c(5..6,w1) d(6..7,w1).
        // At 3 columns: a+b fill 2 cells, CJK needs 2 more (2+2>3) so break at byte 2.
        // Then CJK+c fill 3 cells, d needs 1 more (3+1>3) so break at byte 6.
        let geometry = LineGeometry::new("ab中cd", 0);
        let (breaks, _) = geometry.wrap_breaks_after(3, 0);
        assert_eq!(breaks, vec![2, 6]);
        let (breaks, fill) = geometry.wrap_breaks_after(3, 2);
        assert!(!breaks.is_empty() || fill > 0);
    }
}
