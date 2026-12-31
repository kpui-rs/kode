// @author kongweiguang

#![deny(unsafe_code)]

//! Bounded native preview primitives for Markdown, delimited tables, and offline media.

use core::fmt;

pub mod csv;
pub mod hex;
pub mod markdown;
pub mod media;

pub use csv::{
    CsvCheckpoint, CsvDataTable, CsvFileSource, CsvQueryView, CsvReaderSource, CsvRecord,
    CsvRecordIter, CsvRow, CsvSortState, CsvSource, CsvTableIndex, MAX_CSV_COLUMNS,
    MAX_CSV_PAGE_BYTES, MAX_CSV_PAGE_ROWS, MAX_CSV_RECORD_BYTES, MemoryCsvSource, SortDirection,
    detect_csv_delimiter, parse_csv_record,
};
pub use hex::{
    FileHexSource, HEX_PAGE_BYTES, HexByteInspection, HexError, HexPage, HexSource, HexViewer,
    MAX_HEX_RESIDENT_PAGES, PagedHexCache, SparseHexSource, format_hex_page, inspect_bytes,
    parse_hex_offset,
};
pub use markdown::{
    AdaptiveParseBudget, COALESCE_DEBOUNCE_MS, CodeSpan, CodeSpanKind, INLINE_BOLD, INLINE_CODE,
    INLINE_IMAGE, INLINE_ITALIC, INLINE_LINK, INLINE_PARSE_BUDGET_MS, INLINE_STRIKE,
    InlineImageRef, InlineLink, InlineSpan, LinkKind, MAX_MERMAID_EDGES, MAX_MERMAID_NODES,
    MarkdownBlock, MarkdownBlockKind, MarkdownError, MarkdownLine, MarkdownParser,
    MarkdownPreview, MermaidDiagram, MermaidEdge, MermaidKind, MermaidNode, PlainSyntaxProvider,
    PreviewCodeTokenizer, PreviewSyntaxProvider, PreviewSyncAnchor, RichInline, RichMarkdownBlock,
    RichMarkdownDoc, SimpleCodeTokenizer, SplitScroll, SyncLatch, TableColumnAlign, TocItem,
    active_toc_index, build_rich_markdown, heading_slug, interpolate_preview_y,
    interpolate_source_line, parse_inline, parse_markdown, parse_mermaid, parse_table_alignment,
    render_markdown_html, slice_rich_inline, toggle_task_checkbox_line,
};
pub use media::{
    DecodedImage, DecodedLocalAsset, ImageDimensions, ImageFormat, LocalPathError,
    MAX_LOCAL_IMAGE_FILE_BYTES, MAX_LOCAL_SVG_FILE_BYTES, MediaError, PreviewTransform,
    SvgPrimitive, SvgValidation, decode_image, decode_local_image_file, extract_svg_primitives,
    resolve_local_image_path, resolve_local_markdown_link, sniff_image_dimensions, validate_svg,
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
    /// A raw CSV or TSV record exceeds the 8 MiB source-byte cap.
    CsvRecordTooLarge {
        /// Observed raw record size in bytes.
        bytes: usize,
    },
    /// A CSV or TSV record exceeds the maximum accepted field count.
    CsvTooManyColumns {
        /// Observed number of columns.
        columns: usize,
    },
    /// A CSV source read, seek, or length operation failed.
    CsvIoError,
    /// A bounded CSV index, page, or record allocation could not be reserved.
    CsvAllocationFailed,
    /// A CSV page request exceeds the maximum row count.
    CsvPageTooLarge {
        /// Requested page row count.
        rows: usize,
    },
    /// A materialized CSV page exceeds its retained-memory byte cap.
    CsvPageMemoryExceeded {
        /// Estimated retained page allocation in bytes.
        bytes: usize,
    },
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
            Self::CsvRecordTooLarge { bytes } => write!(
                f,
                "CSV record size ({bytes} bytes) exceeds safety limit (8 MiB)"
            ),
            Self::CsvTooManyColumns { columns } => write!(
                f,
                "CSV column count ({columns}) exceeds safety limit (16,384)"
            ),
            Self::CsvIoError => f.write_str("CSV source read or seek failed"),
            Self::CsvAllocationFailed => f.write_str("CSV bounded allocation failed"),
            Self::CsvPageTooLarge { rows } => write!(
                f,
                "CSV page row count ({rows}) exceeds safety limit (1,024)"
            ),
            Self::CsvPageMemoryExceeded { bytes } => write!(
                f,
                "CSV page size ({bytes} bytes) exceeds safety limit (16 MiB)"
            ),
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
    let Some(pixels) = (width as u64).checked_mul(height as u64) else {
        return Err(PreviewError::ImageBudgetExceeded { width, height });
    };
    let Some(rgba_bytes) = pixels.checked_mul(4) else {
        return Err(PreviewError::ImageBudgetExceeded { width, height });
    };
    if rgba_bytes > MAX_IMAGE_RGBA_BYTES {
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

#[cfg(test)]
mod tests_preview;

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
