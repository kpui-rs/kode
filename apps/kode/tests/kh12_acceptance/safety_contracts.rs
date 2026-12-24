// @author kongweiguang
#![deny(unsafe_code)]

//! `SpecChunk` golden vectors, LSP limits, and preview allocation guards.

use std::sync::Arc;
use std::time::Instant;

use kode_core::services::DocumentId;
use kode_core::services::spec_chunk::SpecValidationPolicy;
use kode_core::services::spec_vectors;
use kode_lsp::{ChannelTransport, LspSession, SyncEligibility, SyncIneligibilityReason};
use kode_preview::csv::{CsvTableIndex, parse_csv_record};
use kode_preview::{
    CsvQuoteState, MAX_CSV_CELL_BYTES, MAX_CSV_COLUMNS, MAX_CSV_PAGE_BYTES, MAX_CSV_PAGE_ROWS,
    MAX_CSV_RECORD_BYTES, MAX_IMAGE_RGBA_BYTES, MAX_IMAGE_SIDE_PX, PreviewError, decode_image,
    scan_csv_record_chunk, validate_preview_image_dimensions,
};

use super::{Metric, must};

/// Runs the K3-11 wire vectors, LSP eligibility/freshness, and K3-10 preview guards.
pub(super) fn run() -> Vec<Metric> {
    vec![
        spec_chunk_vectors(),
        lsp_sync_and_freshness(),
        preview_image_bomb_guards(),
        csv_state_and_budget_guards(),
    ]
}

/// Checks the positive v1 chain and all frozen negative vectors against exact error values.
fn spec_chunk_vectors() -> Metric {
    let started = Instant::now();
    let policy = SpecValidationPolicy::for_session(1, 10, u32::MAX, u32::MAX);
    let valid = must(
        spec_vectors::validate_golden_valid(policy),
        "validate SpecChunk positive vector",
    );
    assert_eq!(valid.depths().len(), 16);
    assert_eq!(valid.string_pool(), "hello");
    assert_eq!(valid.actions().len(), 1);
    let vectors = spec_vectors::invalid_vectors();
    for vector in &vectors {
        assert_eq!(
            kode_core::services::validate_spec_chunk(&vector.bytes, policy),
            Err(vector.expected_error),
            "negative SpecChunk vector {}",
            vector.name
        );
    }
    Metric::new(
        "SpecChunk v1 golden positive and negative vectors",
        "positive_frame_bytes",
        started,
        valid_depth_vector_len(),
        valid_depth_vector_len(),
        vectors.len() as u64 + 1,
    )
}

/// Returns the immutable positive vector size for exact report accounting.
fn valid_depth_vector_len() -> u64 {
    spec_vectors::valid_depth_16_vector().len() as u64
}

/// Tests exact 4 MiB/200k-line limits and rejects stale document and language stamps.
fn lsp_sync_and_freshness() -> Metric {
    let started = Instant::now();
    let mut text = "\n".repeat(kode_lsp::MAX_SYNC_LINES - 1);
    text.push_str(&"x".repeat(kode_lsp::MAX_SYNC_BYTES - text.len()));
    assert!(matches!(
        SyncEligibility::check(&text),
        SyncEligibility::Eligible {
            bytes: kode_lsp::MAX_SYNC_BYTES,
            lines: kode_lsp::MAX_SYNC_LINES
        }
    ));
    assert!(matches!(
        SyncEligibility::check(&format!("{text}x")),
        SyncEligibility::Ineligible {
            reason: SyncIneligibilityReason::ByteLimitExceeded { .. }
        }
    ));
    assert!(matches!(
        SyncEligibility::check(&"\n".repeat(kode_lsp::MAX_SYNC_LINES)),
        SyncEligibility::Ineligible {
            reason: SyncIneligibilityReason::LineLimitExceeded { .. }
        }
    ));

    let (transport, _peer) = ChannelTransport::pair();
    let session = must(
        LspSession::new(Arc::new(transport)),
        "create LSP freshness session",
    );
    let document_id = DocumentId::new(0x4b48_0012);
    let active = session.analysis_stamp(document_id, 20, 3, 5, 8);
    must(
        session.set_current_stamp(active),
        "publish active LSP analysis stamp",
    );
    assert!(session.validate_active_stamp(active).is_ok());
    let old_document = session.analysis_stamp(document_id, 19, 3, 5, 8);
    let old_language = session.analysis_stamp(document_id, 20, 3, 5, 7);
    assert!(session.validate_active_stamp(old_document).is_err());
    assert!(session.validate_active_stamp(old_language).is_err());
    Metric::new(
        "LSP 4 MiB 200k lines and AnalysisStamp freshness",
        "eligible_document_bytes",
        started,
        text.len() as u64,
        text.len() as u64,
        kode_lsp::MAX_SYNC_LINES as u64,
    )
}

/// Builds header-only PNG and JPEG bombs to prove dimensions fail before pixel allocation.
fn preview_image_bomb_guards() -> Metric {
    let started = Instant::now();
    let legal_pixels = must(
        validate_preview_image_dimensions(8_192, 4_096),
        "validate exact legal RGBA budget",
    );
    assert_eq!(legal_pixels * 4, MAX_IMAGE_RGBA_BYTES);
    assert_eq!(MAX_IMAGE_SIDE_PX, 16_384);

    let png = png_header(16_385, 1);
    let jpeg = jpeg_header(16_385, 1);
    assert!(matches!(
        decode_image(&png),
        Err(kode_preview::MediaError::ImageBudgetExceeded)
    ));
    assert!(matches!(
        decode_image(&jpeg),
        Err(kode_preview::MediaError::ImageBudgetExceeded)
    ));
    Metric::new(
        "PNG and JPEG pre-allocation bomb rejection",
        "header_bytes_before_rejection",
        started,
        (png.len() + jpeg.len()) as u64,
        (png.len() + jpeg.len()) as u64,
        2,
    )
}

/// Produces a minimal PNG IHDR prefix whose dimensions exceed the side budget.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes
}

/// Produces a minimal JPEG start-of-frame segment whose width exceeds the side budget.
fn jpeg_header(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x0b, 0x08];
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&[1, 1, 0x11, 0]);
    bytes
}

/// Covers all four continuation states plus enforced CSV cell, record, column, and page limits.
fn csv_state_and_budget_guards() -> Metric {
    let started = Instant::now();
    assert_eq!(
        scan_csv_record_chunk(b"plain", 0, CsvQuoteState::OutsideQuotes).quote_state,
        CsvQuoteState::OutsideQuotes
    );
    assert_eq!(
        scan_csv_record_chunk(b"\"open", 0, CsvQuoteState::OutsideQuotes).quote_state,
        CsvQuoteState::InsideQuotes
    );
    assert_eq!(
        scan_csv_record_chunk(b"\"closed\"", 0, CsvQuoteState::OutsideQuotes).quote_state,
        CsvQuoteState::InsideQuotesPendingEscape
    );
    assert_eq!(
        scan_csv_record_chunk(b"row\r", 0, CsvQuoteState::OutsideQuotes).quote_state,
        CsvQuoteState::PendingCr
    );
    assert_eq!(
        scan_csv_record_chunk(b"\nnext", 0, CsvQuoteState::PendingCr).quote_state,
        CsvQuoteState::OutsideQuotes
    );

    let exact_cell = vec![b'x'; MAX_CSV_CELL_BYTES];
    let parsed = must(
        parse_csv_record(&exact_cell, b','),
        "parse exact CSV cell cap",
    );
    assert_eq!(parsed[0].len(), MAX_CSV_CELL_BYTES);
    assert!(matches!(
        parse_csv_record(&vec![b'x'; MAX_CSV_CELL_BYTES + 1], b','),
        Err(PreviewError::CsvCellTooLarge { bytes }) if bytes == MAX_CSV_CELL_BYTES + 1
    ));
    assert!(matches!(
        parse_csv_record(&vec![b'x'; MAX_CSV_RECORD_BYTES + 1], b','),
        Err(PreviewError::CsvRecordTooLarge { bytes }) if bytes == MAX_CSV_RECORD_BYTES + 1
    ));
    assert!(matches!(
        parse_csv_record(&vec![b','; MAX_CSV_COLUMNS], b','),
        Err(PreviewError::CsvTooManyColumns { columns }) if columns == MAX_CSV_COLUMNS + 1
    ));
    let simple_index = must(
        CsvTableIndex::new(b"a\nb\n".to_vec(), b','),
        "index CSV page fixture",
    );
    assert!(matches!(
        simple_index.page(0, MAX_CSV_PAGE_ROWS + 1),
        Err(PreviewError::CsvPageTooLarge { rows }) if rows == MAX_CSV_PAGE_ROWS + 1
    ));

    let large_rows = format!("{}\n", "y".repeat(MAX_CSV_CELL_BYTES)).repeat(17);
    let large_index = must(
        CsvTableIndex::new(large_rows.into_bytes(), b','),
        "index CSV page-memory fixture",
    );
    assert!(matches!(
        large_index.page(0, 17),
        Err(PreviewError::CsvPageMemoryExceeded { bytes }) if bytes > MAX_CSV_PAGE_BYTES
    ));
    Metric::new(
        "CSV four-state continuation and caps",
        "max_page_bytes",
        started,
        (MAX_CSV_RECORD_BYTES + MAX_CSV_CELL_BYTES) as u64,
        MAX_CSV_PAGE_BYTES as u64,
        4,
    )
}
