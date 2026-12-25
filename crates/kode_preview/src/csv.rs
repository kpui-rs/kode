// @author kongweiguang

//! Streaming RFC-4180 indexing and bounded row paging for CSV and TSV sources.

mod index;
mod parse;
mod query;
mod source;
mod table;

#[cfg(test)]
mod tests;

pub use index::{CsvCheckpoint, CsvRecord, CsvRecordIter, CsvTableIndex};
pub use parse::parse_csv_record;
pub use query::{CsvQueryView, CsvSortState, SortDirection, detect_csv_delimiter};
pub use source::{CsvFileSource, CsvReaderSource, CsvSource, MemoryCsvSource};
pub use table::{CsvDataTable, CsvRow};

/// Maximum raw bytes retained while materializing one logical record.
pub const MAX_CSV_RECORD_BYTES: usize = 8 * 1024 * 1024;
/// Maximum number of columns accepted in one record.
pub const MAX_CSV_COLUMNS: usize = 16_384;
/// Maximum number of rows returned by one bounded page request.
pub const MAX_CSV_PAGE_ROWS: usize = 1_024;
/// Maximum retained cell and row data returned by one page.
pub const MAX_CSV_PAGE_BYTES: usize = 16 * 1024 * 1024;
