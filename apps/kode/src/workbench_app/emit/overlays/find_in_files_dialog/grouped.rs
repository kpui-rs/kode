// @author kongweiguang
#![deny(unsafe_code)]

//! File-grouped row projection for the floating Find in Files results list.

use kode_core::search::SearchHit;

/// One rendered results row: a collapsible file header or a concrete hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FindResultRow<'a> {
    /// File header with its total hit count.
    FileHeader {
        /// Normalized workspace-relative path.
        path: &'a str,
        /// Number of hits in this file.
        count: usize,
    },
    /// One hit row carrying its absolute index in the original hit slice for selection.
    Hit {
        /// Borrowed hit payload.
        hit: &'a SearchHit,
        /// Absolute index in the original hit slice.
        ordinal: usize,
    },
}

/// Groups `hits` by file while preserving first-appearance order.
///
/// The dialog mirrors the sidebar's grouped content results, so users see one header per file
/// followed by its line-numbered hits rather than a flat blur of paths.
#[must_use]
pub(crate) fn build_grouped_result_rows(hits: &[SearchHit]) -> Vec<FindResultRow<'_>> {
    let mut order: Vec<&str> = Vec::new();
    let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let mut by_file: std::collections::BTreeMap<&str, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (index, hit) in hits.iter().enumerate() {
        let path = hit.path.as_str();
        if !counts.contains_key(path) {
            order.push(path);
        }
        *counts.entry(path).or_insert(0) += 1;
        by_file.entry(path).or_default().push(index);
    }
    let mut rows = Vec::with_capacity(hits.len() + order.len());
    for path in order {
        rows.push(FindResultRow::FileHeader {
            path,
            count: counts.get(path).copied().unwrap_or(0),
        });
        for &ordinal in by_file.get(path).map(Vec::as_slice).unwrap_or_default() {
            rows.push(FindResultRow::Hit {
                hit: &hits[ordinal],
                ordinal,
            });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::{FindResultRow, build_grouped_result_rows};
    use kode_core::search::SearchHit;
    use std::sync::Arc;

    fn hit(path: &str, line: u64) -> SearchHit {
        SearchHit {
            path: path.to_owned(),
            line,
            column: 1,
            matched_text: "tok".to_owned(),
            snippet: Arc::from("let tok = 1;"),
            snippet_match_bytes: 4..7,
        }
    }

    #[test]
    fn rows_group_by_file_in_first_appearance_order() {
        let hits = vec![
            hit("a.rs", 1),
            hit("b.rs", 2),
            hit("a.rs", 3),
            hit("b.rs", 4),
            hit("a.rs", 5),
        ];
        let rows = build_grouped_result_rows(&hits);
        assert_eq!(rows.len(), 7);
        assert!(matches!(
            rows[0],
            FindResultRow::FileHeader {
                path: "a.rs",
                count: 3
            }
        ));
        assert!(matches!(rows[1], FindResultRow::Hit { ordinal: 0, .. }));
        assert!(matches!(rows[2], FindResultRow::Hit { ordinal: 2, .. }));
        assert!(matches!(rows[3], FindResultRow::Hit { ordinal: 4, .. }));
        assert!(matches!(
            rows[4],
            FindResultRow::FileHeader {
                path: "b.rs",
                count: 2
            }
        ));
        assert!(matches!(rows[5], FindResultRow::Hit { ordinal: 1, .. }));
        assert!(matches!(rows[6], FindResultRow::Hit { ordinal: 3, .. }));
    }
}
