// @author kongweiguang

//! Shaped grapheme-cluster byte and display-cell geometry shared by editor view paths.

#[derive(Clone, Copy, Debug, Default)]
struct Cluster {
    byte_start: usize,
    byte_end: usize,
    column_start: u64,
    column_end: u64,
    has_base: bool,
    wide: bool,
    emoji: bool,
    regional_count: u8,
    tab: bool,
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
    pub(in crate::view) fn new(text: &str, start_column: u64) -> Self {
        let mut geometry = Self {
            clusters: Vec::new(),
            text_len: text.len(),
            end_column: start_column,
        };
        let mut column = start_column;
        let mut join_next = false;
        for (byte, character) in text.char_indices() {
            let end = byte.saturating_add(character.len_utf8());
            let combining = is_extend(character);
            let regional = is_regional_indicator(character);
            let extends_previous = !geometry.clusters.is_empty()
                && (combining
                    || character == '\u{200d}'
                    || join_next
                    || (regional
                        && geometry
                            .clusters
                            .last()
                            .is_some_and(|cluster| cluster.regional_count == 1)));
            if extends_previous {
                if let Some(cluster) = geometry.clusters.last_mut() {
                    cluster.byte_end = end;
                    cluster.wide |= is_wide(character);
                    cluster.emoji |= is_emoji(character) || regional;
                    if regional {
                        cluster.regional_count = cluster.regional_count.saturating_add(1);
                    }
                    if !combining && character != '\u{200d}' {
                        cluster.has_base = true;
                    }
                    cluster.column_end = cluster_width_end(*cluster, cluster.column_start);
                    column = cluster.column_end;
                }
            } else {
                let mut cluster = Cluster {
                    byte_start: byte,
                    byte_end: end,
                    column_start: column,
                    column_end: column,
                    has_base: !combining && character != '\u{200d}',
                    wide: is_wide(character),
                    emoji: is_emoji(character) || regional,
                    regional_count: u8::from(regional),
                    tab: character == '\t',
                };
                cluster.column_end = cluster_width_end(cluster, column);
                column = cluster.column_end;
                geometry.clusters.push(cluster);
            }
            join_next = character == '\u{200d}';
        }
        geometry.end_column = column;
        geometry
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

    /// Returns byte offsets where shaped content crosses a soft-wrap cell limit.
    pub(in crate::view) fn wrap_breaks(&self, columns: u64) -> Vec<u64> {
        self.wrap_breaks_after(columns, 0).0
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

    /// Maps an endpoint to a wrapped row while respecting forward or backward cluster affinity.
    pub(in crate::view) fn wrapped_position_with_affinity(
        &self,
        byte: usize,
        columns: u64,
        forward: bool,
    ) -> (u64, u64) {
        let target = self.snap_byte(byte, forward);
        let column = self.column_at_byte(target, forward);
        let breaks = self.wrap_breaks(columns);
        let segment = breaks.partition_point(|boundary| *boundary <= target as u64) as u64;
        let segment_start_byte = breaks
            .get(segment.saturating_sub(1) as usize)
            .copied()
            .unwrap_or(0) as usize;
        let start_column = self.column_at_byte(segment_start_byte, false);
        (segment, column.saturating_sub(start_column))
    }
}

fn cluster_width_end(cluster: Cluster, column: u64) -> u64 {
    if cluster.byte_start < cluster.byte_end && cluster.has_base {
        if cluster.tab {
            return column.saturating_add(4 - column % 4);
        }
        return column.saturating_add(if cluster.wide || cluster.emoji { 2 } else { 1 });
    }
    column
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

fn is_regional_indicator(character: char) -> bool {
    (0x1f1e6..=0x1f1ff).contains(&(character as u32))
}

fn is_emoji(character: char) -> bool {
    let value = character as u32;
    matches!(value, 0x1f000..=0x1faff | 0x2600..=0x27bf)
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
            | 0x20000..=0x3fffd
    )
}

#[cfg(test)]
mod tests {
    use super::LineGeometry;

    /// Keeps ASCII, CJK, marks, joined emoji, and tabs on their shaped cell boundaries.
    #[test]
    fn shaped_geometry_round_trips_supported_graphemes() {
        let samples = [
            ("abc", vec![0, 1, 2, 3], 3),
            ("中", vec![0, 3], 2),
            ("e\u{301}", vec![0, 3], 1),
            ("👩\u{200d}💻", vec![0, 11], 2),
            ("a\tb", vec![0, 1, 2, 3], 5),
        ];
        for (text, boundaries, width) in samples {
            let geometry = LineGeometry::new(text, 0);
            assert_eq!(geometry.end_column(), width);
            for boundary in boundaries {
                assert_eq!(geometry.snap_byte(boundary, false), boundary);
            }
        }
        let combining = LineGeometry::new("e\u{301}", 0);
        assert_eq!(combining.snap_byte(1, false), 0);
        assert_eq!(combining.snap_byte(1, true), 3);
    }
}
