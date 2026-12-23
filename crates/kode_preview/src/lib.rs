// @author kongweiguang

#![deny(unsafe_code)]

//! Bounded native preview primitives for Markdown, delimited tables, and offline media.

use core::fmt;

pub mod csv;
pub mod markdown;
pub mod media;

pub use csv::{CsvCheckpoint, CsvDataTable, CsvRecord, CsvRecordIter, CsvRow, CsvTableIndex};
pub use markdown::{
    CodeSpan, CodeSpanKind, MarkdownBlock, MarkdownBlockKind, MarkdownError, MarkdownLine,
    MarkdownParser, MarkdownPreview, PreviewCodeTokenizer, SimpleCodeTokenizer, parse_markdown,
};
pub use media::{
    ImageDimensions, ImageFormat, MediaError, PreviewTransform, SvgValidation,
    sniff_image_dimensions, validate_svg,
};

/// Largest decoded raster dimension on either axis.
pub const MAX_IMAGE_SIDE_PX: u32 = 16_384;
/// Largest decoded RGBA8 surface, including four bytes per pixel.
pub const MAX_IMAGE_RGBA_BYTES: u64 = 128 * 1024 * 1024;
/// Combined SVG element and path budget.
pub const MAX_SVG_NODES_AND_PATHS: usize = 32_768;
/// Maximum total decoded image pixels implied by the RGBA8 byte budget.
pub const MAX_PREVIEW_IMAGE_PIXELS: u64 = MAX_IMAGE_RGBA_BYTES / 4;
/// Maximum extracted UTF-8 CSV or TSV cell size.
pub const MAX_CSV_CELL_BYTES: usize = 1024 * 1024;
/// Sparse source window size used by the delimited table index.
pub const CSV_CHECKPOINT_BYTES: usize = 64 * 1024;

/// Native instant preview content category.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreviewKind {
    /// Streaming chunk-virtualized Markdown document preview.
    Markdown,
    /// Million-row CSV or TSV preview reusing KPUI virtual tables.
    DelimitedTable,
    /// Raster image or SVG vector preview supporting smooth zoom and pixel-grid inspection.
    RasterOrVectorImage,
}

/// Error model for bounded preview parsing and resource checks.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewError {
    /// Image dimensions are zero, exceed a side limit, or exceed the RGBA8 byte budget.
    ImageBudgetExceeded {
        /// Image width in pixels.
        width: u32,
        /// Image height in pixels.
        height: u32,
    },
    /// An extracted CSV or TSV cell exceeds the configured byte cap.
    CsvCellTooLarge {
        /// Observed decoded cell size in bytes.
        bytes: usize,
    },
    /// A CSV or TSV record has invalid quoting or delimiter placement.
    InvalidCsvRecord,
    /// A parsed CSV or TSV cell is not valid UTF-8.
    CsvInvalidUtf8,
    /// The delimited table metadata could not be represented by the shared data model.
    CsvTableInvalid,
}

impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ImageBudgetExceeded { width, height } => write!(
                f,
                "preview image dimensions {width}x{height} exceed the 16,384-side or 128 MiB RGBA8 budget"
            ),
            Self::CsvCellTooLarge { bytes } => write!(
                f,
                "CSV cell size ({bytes} bytes) exceeds safety limit ({MAX_CSV_CELL_BYTES} bytes)"
            ),
            Self::InvalidCsvRecord => f.write_str("CSV record has invalid quoting or delimiters"),
            Self::CsvInvalidUtf8 => f.write_str("CSV cell is not valid UTF-8"),
            Self::CsvTableInvalid => f.write_str("CSV table dimensions are not supported"),
        }
    }
}

impl core::error::Error for PreviewError {}

/// Returns the pixel count after enforcing per-side and decoded RGBA8 memory limits.
pub const fn validate_preview_image_dimensions(
    width: u32,
    height: u32,
) -> Result<u64, PreviewError> {
    if width == 0 || height == 0 || width > MAX_IMAGE_SIDE_PX || height > MAX_IMAGE_SIDE_PX {
        return Err(PreviewError::ImageBudgetExceeded { width, height });
    }
    let pixels = (width as u64) * (height as u64);
    if pixels * 4 > MAX_IMAGE_RGBA_BYTES {
        return Err(PreviewError::ImageBudgetExceeded { width, height });
    }
    Ok(pixels)
}

/// Continuation state for the RFC-4180 scanner across sparse byte windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CsvQuoteState {
    /// Outside a quoted field; an unquoted line break ends a record.
    #[default]
    OutsideQuotes,
    /// A record-ending carriage return was consumed; an optional next LF belongs to it.
    PendingCr,
    /// Inside a quoted field; embedded line breaks are cell data.
    InsideQuotes,
    /// A quote inside a field may be an escaped quote or the closing quote.
    InsideQuotesPendingEscape,
}

/// Result of scanning one CSV record from a byte window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CsvRecordScan {
    /// Byte offset after the record terminator, or `bytes.len()` when the window ended first.
    pub next_offset: usize,
    /// State to pass when scanning the next window.
    pub quote_state: CsvQuoteState,
    /// Whether an unquoted record terminator was consumed in this call.
    pub record_complete: bool,
}

/// Scans one RFC-4180 record from `bytes[start..]`, preserving quote and CRLF state across windows.
#[must_use]
pub const fn scan_csv_record_chunk(
    bytes: &[u8],
    start: usize,
    initial_state: CsvQuoteState,
) -> CsvRecordScan {
    let len = bytes.len();
    if start >= len {
        return CsvRecordScan {
            next_offset: len,
            quote_state: initial_state,
            record_complete: false,
        };
    }
    let mut index = start;
    let mut state = initial_state;
    while index < len {
        let byte = bytes[index];
        match state {
            CsvQuoteState::OutsideQuotes => match byte {
                b'"' => {
                    state = CsvQuoteState::InsideQuotes;
                    index += 1;
                }
                b'\n' => {
                    return CsvRecordScan {
                        next_offset: index + 1,
                        quote_state: CsvQuoteState::OutsideQuotes,
                        record_complete: true,
                    };
                }
                b'\r' => {
                    return CsvRecordScan {
                        next_offset: index + 1,
                        quote_state: CsvQuoteState::PendingCr,
                        record_complete: true,
                    };
                }
                _ => index += 1,
            },
            CsvQuoteState::PendingCr => {
                state = CsvQuoteState::OutsideQuotes;
                if byte == b'\n' {
                    index += 1;
                }
            }
            CsvQuoteState::InsideQuotes => {
                if byte == b'"' {
                    state = CsvQuoteState::InsideQuotesPendingEscape;
                }
                index += 1;
            }
            CsvQuoteState::InsideQuotesPendingEscape => {
                if byte == b'"' {
                    state = CsvQuoteState::InsideQuotes;
                    index += 1;
                } else {
                    state = CsvQuoteState::OutsideQuotes;
                }
            }
        }
    }
    CsvRecordScan {
        next_offset: len,
        quote_state: state,
        record_complete: false,
    }
}

/// Returns the record end for a contiguous slice, including both bytes of a CRLF terminator.
#[must_use]
pub const fn scan_csv_record_end(bytes: &[u8], start: usize) -> usize {
    let scan = scan_csv_record_chunk(bytes, start, CsvQuoteState::OutsideQuotes);
    if scan.record_complete
        && matches!(scan.quote_state, CsvQuoteState::PendingCr)
        && scan.next_offset < bytes.len()
        && bytes[scan.next_offset] == b'\n'
    {
        scan.next_offset + 1
    } else {
        scan.next_offset
    }
}
