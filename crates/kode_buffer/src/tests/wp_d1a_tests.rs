// @author kongweiguang
#![deny(unsafe_code)]

//! Wave D / WP-D1a tests for bounded 64 MiB mmap reads, truncation, retry, WAL, and EOL/encoding.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::buffer::piece_table::PieceTable;
use crate::{
    BufferError, BufferStrategy, ByteOffset, DocumentId, DocumentRevision, Edit, LineEnding,
    MAX_BOUNDED_WINDOW_BYTES, MMAP_STRATEGY_THRESHOLD_BYTES, RecoveryId, RecoveryStatus,
    RecoveryStream, SAVE_RETRY_BACKOFF_MS, SaveFailureKind, SaveOutcome, TextBuffer, TextEncoding,
    WAL_DEBOUNCE_MS, WalDebounceGate, classify_save_io_error, discard_recovery_dir,
    has_binary_nul_in_header, inspect_recovery_dir, retry_transient_save,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-wpd1a-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn large_64mib_file_uses_paged_mmap_bounded_window_and_seeks_line_500k() {
    let dir = TempDir::new("64mib");
    let path = dir.0.join("big.log");
    {
        let mut file = File::create(&path).unwrap_or_else(|e| panic!("{e}"));
        // Write 610,000 fixed-width 111-byte lines (~64.6 MiB > 64 MiB / 32 MiB threshold).
        let line = format!("{:0>110}\n", "line_payload");
        let chunk = line.repeat(500);
        for _ in 0..1220 {
            file.write_all(chunk.as_bytes())
                .unwrap_or_else(|e| panic!("{e}"));
        }
    }
    let meta_len = fs::metadata(&path).unwrap_or_else(|e| panic!("{e}")).len();
    assert!(meta_len >= 64 * 1024 * 1024);
    assert_eq!(
        BufferStrategy::select_for_file_size(meta_len),
        BufferStrategy::PagedReadOnlyMmap
    );

    let buffer = TextBuffer::open(&path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(buffer.strategy(), BufferStrategy::PagedReadOnlyMmap);
    assert!(buffer.len() >= MMAP_STRATEGY_THRESHOLD_BYTES);

    // Bounded window clamps strictly to MAX_BOUNDED_WINDOW_BYTES (256 KiB).
    let win = buffer
        .read_bounded_window(ByteOffset::ZERO, usize::MAX)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(win.len() <= MAX_BOUNDED_WINDOW_BYTES);
    assert!(!win.is_empty());

    // Advance progressive sparse index incrementally and seek to line 500,000.
    while !buffer.index_progress().is_complete() {
        buffer
            .advance_index(64)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    let off = buffer
        .line_to_offset(500_000)
        .unwrap_or_else(|e| panic!("{e}"));
    let snippet = buffer
        .read_bounded_text_window(off, 256)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(snippet.contains("line_payload"));
}

#[test]
fn external_truncation_of_paged_file_never_panics() {
    let dir = TempDir::new("truncate");
    let path = dir.0.join("shrink.txt");
    let line = "abcdefghij\n";
    let body = line.repeat(4000);
    fs::write(&path, &body).unwrap_or_else(|e| panic!("{e}"));

    let buffer = TextBuffer::open_with_consistency_policy(
        &path,
        DocumentId::new(42),
        Some(crate::SourceConsistencyPolicy::LiveReadOnly),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    // Truncate the backing file externally while the buffer stays open.
    let file = File::options()
        .write(true)
        .open(&path)
        .unwrap_or_else(|e| panic!("{e}"));
    file.set_len(32).unwrap_or_else(|e| panic!("{e}"));
    drop(file);

    // Reads beyond the truncated length must return safely without panicking or UB.
    let res = buffer.read_bounded_window(ByteOffset(1024), 4096);
    if let Ok(bytes) = res {
        assert!(bytes.len() <= 4096);
    }
}

#[test]
fn binary_header_nul_and_invalid_utf8_protect_disk_bytes() {
    let dir = TempDir::new("protect");
    let bin_path = dir.0.join("blob.bin");
    let mut blob = b"hello".to_vec();
    blob.push(0);
    blob.extend_from_slice(b"world");
    fs::write(&bin_path, &blob).unwrap_or_else(|e| panic!("{e}"));
    assert!(has_binary_nul_in_header(&blob));

    let mut bin_buf = TextBuffer::open(&bin_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(bin_buf.metadata().is_binary_protected());
    assert_eq!(
        bin_buf.apply_edit(ByteOffset::ZERO, ByteOffset::ZERO, "x"),
        Err(BufferError::ContentProtected)
    );
    assert_eq!(fs::read(&bin_path).unwrap_or_default(), blob);

    let bad_path = dir.0.join("bad.utf8");
    let bad_bytes = vec![0x61, 0xff, 0xfe, 0x00, 0x62];
    fs::write(&bad_path, &bad_bytes).unwrap_or_else(|e| panic!("{e}"));
    let mut bad_buf = TextBuffer::open(&bad_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(bad_buf.metadata().is_binary_protected());
    assert_eq!(
        bad_buf.apply_edit(ByteOffset::ZERO, ByteOffset::ZERO, "z"),
        Err(BufferError::ContentProtected)
    );
    assert_eq!(fs::read(&bad_path).unwrap_or_default(), bad_bytes);
}

#[test]
fn crlf_utf8_bom_and_gb18030_round_trip_and_single_undo_eol_convert() {
    let dir = TempDir::new("roundtrip");

    // UTF-8 BOM + CRLF round-trip.
    let bom_path = dir.0.join("bom.txt");
    let mut bom_bytes = vec![0xef, 0xbb, 0xbf];
    bom_bytes.extend_from_slice("line1\r\n你好\r\n".as_bytes());
    fs::write(&bom_path, &bom_bytes).unwrap_or_else(|e| panic!("{e}"));
    let mut bom_buf = TextBuffer::open(&bom_path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(bom_buf.metadata().encoding(), TextEncoding::Utf8);
    assert!(bom_buf.metadata().has_bom());
    assert_eq!(bom_buf.metadata().line_ending(), LineEnding::CrLf);
    assert!(matches!(
        bom_buf.save().unwrap_or_else(|e| panic!("{e}")),
        SaveOutcome::Committed { .. }
    ));
    assert_eq!(fs::read(&bom_path).unwrap_or_default(), bom_bytes);

    // Single-revision EOL conversion CRLF -> LF.
    let rev_before = bom_buf.revision();
    assert!(
        bom_buf
            .convert_line_ending(LineEnding::Lf)
            .unwrap_or_else(|e| panic!("{e}"))
    );
    assert_eq!(bom_buf.revision().raw(), rev_before.raw() + 1);
    assert_eq!(bom_buf.metadata().line_ending(), LineEnding::Lf);
    assert!(!bom_buf.read_text().unwrap_or_default().contains('\r'));

    // GB18030 round-trip.
    let gb_path = dir.0.join("legacy.gb");
    let (gb_encoded, _, had_err) = encoding_rs::GB18030.encode("中文\r\n测试\r\n");
    assert!(!had_err);
    fs::write(&gb_path, gb_encoded.as_ref()).unwrap_or_else(|e| panic!("{e}"));
    let mut gb_buf = TextBuffer::open_with_encoding(&gb_path, TextEncoding::Gb18030)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(gb_buf.metadata().encoding(), TextEncoding::Gb18030);
    gb_buf
        .apply_edit(ByteOffset::ZERO, ByteOffset::ZERO, "!")
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(
        gb_buf.save().unwrap_or_else(|e| panic!("{e}")),
        SaveOutcome::Committed { .. }
    ));
    let saved = fs::read(&gb_path).unwrap_or_default();
    let (decoded, _, err) = encoding_rs::GB18030.decode(&saved);
    assert!(!err);
    assert_eq!(decoded, "!中文\r\n测试\r\n");
}

#[test]
fn retry_backoff_uses_50_150_400_and_classifies_permission_denied() {
    let mut sleeps = Vec::new();
    let mut attempts = 0_usize;
    let res = retry_transient_save(
        || {
            attempts += 1;
            if attempts < 4 {
                Err(io::Error::from_raw_os_error(32))
            } else {
                Ok("ok")
            }
        },
        |d| sleeps.push(d.as_millis() as u64),
    );
    assert_eq!(res.unwrap_or_default(), "ok");
    assert_eq!(attempts, 4);
    assert_eq!(sleeps, SAVE_RETRY_BACKOFF_MS.to_vec());

    let denied = io::Error::new(ErrorKind::PermissionDenied, "read-only");
    assert_eq!(
        classify_save_io_error(&denied),
        SaveFailureKind::ReadOnlyOrPermissionDenied
    );
    let mut denied_calls = 0_usize;
    let err = retry_transient_save(
        || -> io::Result<()> {
            denied_calls += 1;
            Err(io::Error::new(ErrorKind::PermissionDenied, "read-only"))
        },
        |_| panic!("must not retry permission denied"),
    );
    assert!(err.is_err());
    assert_eq!(denied_calls, 1);
}

#[test]
fn wal_debounce_gate_and_crash_recovery_lifecycle() {
    let mut gate = WalDebounceGate::standard();
    let t0 = Instant::now();
    assert!(!gate.should_flush(t0));
    gate.mark_dirty(t0);
    assert!(gate.is_pending());
    assert!(!gate.should_flush(t0 + Duration::from_millis(WAL_DEBOUNCE_MS - 1)));
    assert!(gate.should_flush(t0 + Duration::from_millis(WAL_DEBOUNCE_MS)));
    gate.mark_flushed();
    assert!(!gate.is_pending());

    let dir = TempDir::new("wal");
    let wal_root = dir.0.join("wal");
    let target = dir.0.join("doc.txt");
    fs::write(&target, "alpha\n").unwrap_or_else(|e| panic!("{e}"));

    let rec_id = RecoveryId::from_bytes([0x5a; 16]);
    let stream = RecoveryStream::open_with_root(&wal_root, &target, DocumentId::new(1), rec_id)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut table = PieceTable::from_text("alpha\n").unwrap_or_else(|e| panic!("{e}"));
    let edit = Edit::new(ByteOffset(5), ByteOffset(5), " beta");
    table
        .replace(edit.start(), edit.end(), edit.replacement())
        .unwrap_or_else(|e| panic!("{e}"));
    stream
        .append_transaction(DocumentRevision::new(1), &[edit], &table)
        .unwrap_or_else(|e| panic!("{e}"));
    // Simulate hard kill by dropping the stream without saving or committing a discard.
    drop(stream);

    let summary = inspect_recovery_dir(&wal_root, &target, DocumentId::new(1))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(summary.has_unclean_wal);
    assert!(summary.wal_file_count >= 1);

    let reopened = RecoveryStream::open_with_root(&wal_root, &target, DocumentId::new(1), rec_id)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut recovered = PieceTable::from_text("alpha\n").unwrap_or_else(|e| panic!("{e}"));
    let status = reopened
        .recover(&mut recovered)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(status, RecoveryStatus::RecoveryAvailable { .. }));
    assert_eq!(recovered.read_text().unwrap_or_default(), "alpha beta\n");
    drop(reopened);

    discard_recovery_dir(&wal_root, &target, DocumentId::new(1))
        .unwrap_or_else(|e| panic!("{e}"));
    let after = inspect_recovery_dir(&wal_root, &target, DocumentId::new(1))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!after.has_unclean_wal);
}
