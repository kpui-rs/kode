// @author kongweiguang
#![deny(unsafe_code)]

//! Streaming delimiter detection, sorting, and filtering over `CsvTableIndex` (50k+ rows).

use std::sync::Arc;

use crate::PreviewError;

use super::CsvTableIndex;

/// Three-state column sort order for the CSV/TSV virtual table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortDirection {
    /// Original file row order.
    #[default]
    None,
    /// Ascending lexicographical/numeric comparison.
    Asc,
    /// Descending lexicographical/numeric comparison.
    Desc,
}

impl SortDirection {
    /// Cycles `None -> Asc -> Desc -> None`.
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::None => Self::Asc,
            Self::Asc => Self::Desc,
            Self::Desc => Self::None,
        }
    }
}

/// Active column sort descriptor for [`CsvQueryView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CsvSortState {
    /// Zero-based column index.
    pub column: usize,
    /// Active sort direction.
    pub direction: SortDirection,
}

/// Detects the most likely CSV/TSV delimiter (`,` / `\t` / `;`) from the first sample line.
#[must_use]
pub fn detect_csv_delimiter(sample: &[u8]) -> u8 {
    let first_line = sample.split(|b| *b == b'\n').next().unwrap_or(sample);
    let mut commas = 0_usize;
    let mut tabs = 0_usize;
    let mut semis = 0_usize;
    let mut in_quotes = false;
    for &b in first_line {
        match b {
            b'"' => in_quotes = !in_quotes,
            b',' if !in_quotes => commas += 1,
            b'\t' if !in_quotes => tabs += 1,
            b';' if !in_quotes => semis += 1,
            _ => {}
        }
    }
    if tabs >= commas && tabs >= semis && tabs > 0 {
        b'\t'
    } else if semis > commas && semis > 0 {
        b';'
    } else {
        b','
    }
}

/// Bounded streaming query facade over [`CsvTableIndex`] supporting sorting and filtering.
#[derive(Clone, Debug)]
pub struct CsvQueryView {
    index: Arc<CsvTableIndex>,
    headers: Vec<String>,
    sort: CsvSortState,
    filter: String,
    /// Optional materialized permutation of data-row indices (1-based source indices) when sorted/filtered.
    active_order: Option<Vec<u64>>,
}

impl CsvQueryView {
    /// Creates a streaming view over `index`, reading only row 0 as header metadata.
    pub fn new(index: Arc<CsvTableIndex>) -> Result<Self, PreviewError> {
        let headers = index
            .record(0)?
            .map(|r| r.cells().to_vec())
            .unwrap_or_default();
        Ok(Self {
            index,
            headers,
            sort: CsvSortState::default(),
            filter: String::new(),
            active_order: None,
        })
    }

    /// Returns parsed column header names.
    #[must_use]
    pub fn headers(&self) -> &[String] {
        &self.headers
    }

    /// Returns active sort state.
    #[must_use]
    pub const fn sort(&self) -> CsvSortState {
        self.sort
    }

    /// Returns active case-insensitive filter string.
    #[must_use]
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Returns total logical data rows (excluding header row 0) matching the active filter.
    #[must_use]
    pub fn visible_row_count(&self) -> u64 {
        if let Some(order) = self.active_order.as_ref() {
            order.len() as u64
        } else {
            self.index.row_count().saturating_sub(1)
        }
    }

    /// Toggles sorting on `column` (`None -> Asc -> Desc -> None`).
    pub fn toggle_sort(&mut self, column: usize) -> Result<(), PreviewError> {
        if self.sort.column == column {
            self.sort.direction = self.sort.direction.cycle();
        } else {
            self.sort = CsvSortState {
                column,
                direction: SortDirection::Asc,
            };
        }
        self.rebuild_order()
    }

    /// Sets the case-insensitive substring filter and rebuilds visible indices lazily.
    pub fn set_filter(&mut self, filter: impl Into<String>) -> Result<(), PreviewError> {
        self.filter = filter.into();
        self.rebuild_order()
    }

    /// Fetches a bounded display window `[offset, offset + count)` of data rows.
    pub fn visible_window(&self, offset: u64, count: usize) -> Result<Vec<Vec<String>>, PreviewError> {
        let mut out = Vec::with_capacity(count.min(256));
        if let Some(order) = self.active_order.as_ref() {
            let start = usize::try_from(offset).unwrap_or(usize::MAX);
            for &src_idx in order.iter().skip(start).take(count) {
                if let Some(rec) = self.index.record(src_idx)? {
                    out.push(rec.cells().to_vec());
                }
            }
        } else {
            let page = self.index.page(offset.saturating_add(1), count)?;
            for rec in page {
                out.push(rec.cells().to_vec());
            }
        }
        Ok(out)
    }

    fn rebuild_order(&mut self) -> Result<(), PreviewError> {
        let needle = self.filter.trim().to_ascii_lowercase();
        let needs_order = !needle.is_empty() || self.sort.direction != SortDirection::None;
        if !needs_order {
            self.active_order = None;
            return Ok(());
        }
        let total_data = self.index.row_count().saturating_sub(1);
        let mut keys: Vec<(u64, String)> = Vec::new();
        let mut cursor = 1_u64;
        while cursor <= total_data {
            let chunk = self.index.page(cursor, 512)?;
            if chunk.is_empty() {
                break;
            }
            for rec in chunk {
                if !needle.is_empty()
                    && !rec
                        .cells()
                        .iter()
                        .any(|c| c.to_ascii_lowercase().contains(&needle))
                {
                    continue;
                }
                let sort_val = rec
                    .cells()
                    .get(self.sort.column)
                    .map_or("", String::as_str)
                    .to_owned();
                keys.push((rec.row_index(), sort_val));
            }
            cursor = cursor.saturating_add(512);
        }
        match self.sort.direction {
            SortDirection::Asc => keys.sort_by(|a, b| compare_cell(&a.1, &b.1)),
            SortDirection::Desc => keys.sort_by(|a, b| compare_cell(&b.1, &a.1)),
            SortDirection::None => {}
        }
        self.active_order = Some(keys.into_iter().map(|(idx, _)| idx).collect());
        Ok(())
    }
}

fn compare_cell(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(na), Ok(nb)) if na.is_finite() && nb.is_finite() => na.total_cmp(&nb),
        _ => a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()),
    }
}
