// @author kongweiguang
#![deny(unsafe_code)]

//! Regression tests for BOM-first detection, legacy round-trips, and strategy policy.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{
    BufferError, BufferStrategy, ByteOffset, MMAP_STRATEGY_THRESHOLD_BYTES, SaveOutcome,
    SourceConsistencyPolicy, TextBuffer, TextEncoding,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kode-b3-encoding-{label}-{}-{serial}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("{error}"));
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap_or_else(|error| panic!("{error}"));
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("{error}"))
}

fn encode_fixture(text: &str, encoding: TextEncoding, has_bom: bool) -> Vec<u8> {
    let mut output = Vec::new();
    if has_bom {
        match encoding {
            TextEncoding::Utf8 => output.extend_from_slice(&[0xef, 0xbb, 0xbf]),
            TextEncoding::Utf16Le => output.extend_from_slice(&[0xff, 0xfe]),
            TextEncoding::Utf16Be => output.extend_from_slice(&[0xfe, 0xff]),
            TextEncoding::Gbk | TextEncoding::Gb18030 | TextEncoding::ShiftJis => {}
        }
    }
    match encoding {
        TextEncoding::Utf8 => output.extend_from_slice(text.as_bytes()),
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            for unit in text.encode_utf16() {
                output.extend_from_slice(&if encoding == TextEncoding::Utf16Le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
        }
        TextEncoding::Gbk | TextEncoding::Gb18030 | TextEncoding::ShiftJis => {
            let descriptor = match encoding {
                TextEncoding::Gbk => encoding_rs::GBK,
                TextEncoding::Gb18030 => encoding_rs::GB18030,
                TextEncoding::ShiftJis => encoding_rs::SHIFT_JIS,
                _ => encoding_rs::UTF_8,
            };
            let (encoded, _, errors) = descriptor.encode(text);
            assert!(!errors);
            output.extend_from_slice(&encoded);
        }
    }
    output
}

fn assert_round_trip(label: &str, encoding: TextEncoding, text: &str, has_bom: bool) {
    let directory = TestDir::new(label);
    let path = directory.file("fixture.txt");
    let bytes = encode_fixture(text, encoding, has_bom);
    write(&path, &bytes);

    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(buffer.metadata().encoding(), encoding);
    assert_eq!(buffer.metadata().has_bom(), has_bom);
    assert!(!buffer.metadata().is_binary_protected());
    assert_eq!(buffer.read_text().unwrap_or_default(), text);

    let first = text.chars().next().unwrap_or(' ');
    buffer
        .apply_edit(
            ByteOffset(0),
            ByteOffset(first.len_utf8() as u64),
            &first.to_string(),
        )
        .unwrap_or_else(|error| panic!("{error}"));
    let outcome = buffer.save().unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(outcome, SaveOutcome::Committed { .. }));
    assert_eq!(read(&path), bytes);
    assert_eq!(buffer.metadata().encoding(), encoding);
    assert_eq!(buffer.metadata().has_bom(), has_bom);
}

#[test]
fn utf8_prefix_detection_allows_a_scalar_split_at_the_sample_end() {
    let (text, invalid) = super::decode_sample(&[b'a', 0xf0, 0x9f], TextEncoding::Utf8, false);
    assert_eq!(text, "a");
    assert!(!invalid);
}

#[test]
fn legacy_detector_keeps_gb_and_shift_jis_families() {
    let (gbk, _, _) = encoding_rs::GBK.encode("中文\r\nsecond\n");
    let shift_text = "日本語の文章を確認します。".repeat(40);
    let (shift_jis, _, _) = encoding_rs::SHIFT_JIS.encode(&shift_text);
    assert_eq!(
        super::detect_legacy_encoding(gbk.as_ref(), true),
        TextEncoding::Gbk
    );
    assert_eq!(
        super::detect_legacy_encoding(shift_jis.as_ref(), true),
        TextEncoding::ShiftJis
    );
}

#[test]
fn utf16le_with_bom_round_trips_without_binary_protection() {
    assert_round_trip(
        "utf16le-bom",
        TextEncoding::Utf16Le,
        "ASCII heavy\r\n第二行\nthird\r\n",
        true,
    );
}

#[test]
fn utf16be_with_bom_round_trips_without_binary_protection() {
    assert_round_trip(
        "utf16be-bom",
        TextEncoding::Utf16Be,
        "ASCII heavy\r\n第二行\nthird\r\n",
        true,
    );
}

#[test]
fn utf16le_without_bom_is_detected_as_text() {
    assert_round_trip(
        "utf16le-plain",
        TextEncoding::Utf16Le,
        "ASCII heavy\r\nsecond line\nthird\r\n",
        false,
    );
}

#[test]
fn utf16be_without_bom_is_detected_as_text() {
    assert_round_trip(
        "utf16be-plain",
        TextEncoding::Utf16Be,
        "ASCII heavy\r\nsecond line\nthird\r\n",
        false,
    );
}

#[test]
fn gb18030_round_trips_without_binary_protection() {
    assert_round_trip(
        "gb18030",
        TextEncoding::Gb18030,
        "中文😀\r\nsecond\n第三\r\n",
        false,
    );
}

#[test]
fn bom_takes_precedence_over_a_conflicting_requested_encoding() {
    let directory = TestDir::new("bom-first");
    let path = directory.file("bom.txt");
    let bytes = encode_fixture("bom text\r\n", TextEncoding::Utf16Le, true);
    write(&path, &bytes);

    let buffer = TextBuffer::open_with_encoding(&path, TextEncoding::Utf8)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(buffer.metadata().encoding(), TextEncoding::Utf16Le);
    assert!(buffer.metadata().has_bom());
    assert!(!buffer.metadata().is_binary_protected());
    assert_eq!(buffer.read_text().unwrap_or_default(), "bom text\r\n");
}

#[test]
fn strategy_boundary_and_source_policy_are_consistent() {
    assert_eq!(
        BufferStrategy::select_for_file_size(MMAP_STRATEGY_THRESHOLD_BYTES - 1),
        BufferStrategy::InMemoryPieceTable
    );
    assert_eq!(
        BufferStrategy::select_for_file_size(MMAP_STRATEGY_THRESHOLD_BYTES),
        BufferStrategy::PagedReadOnlyMmap
    );

    let directory = TestDir::new("a09");
    let small_path = directory.file("small.txt");
    write(&small_path, b"small text\n");
    let small = TextBuffer::open(&small_path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(small.strategy(), BufferStrategy::InMemoryPieceTable);
    assert_eq!(
        small.metadata().source_policy(),
        SourceConsistencyPolicy::OwnedMemory
    );

    let large_path = directory.file("large.txt");
    let file = File::create(&large_path).unwrap_or_else(|error| panic!("{error}"));
    file.set_len(MMAP_STRATEGY_THRESHOLD_BYTES)
        .unwrap_or_else(|error| panic!("{error}"));
    drop(file);
    let large = TextBuffer::open(&large_path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(large.strategy(), BufferStrategy::PagedReadOnlyMmap);
    #[cfg(windows)]
    assert_eq!(
        large.metadata().source_policy(),
        SourceConsistencyPolicy::StableHandle
    );
    #[cfg(not(windows))]
    assert_eq!(
        large.metadata().source_policy(),
        SourceConsistencyPolicy::LiveReadOnly
    );
}

#[test]
fn live_read_only_policy_is_reported_and_enforced() {
    let directory = TestDir::new("live-read-only");
    let path = directory.file("live.txt");
    write(&path, b"live text\n");
    let mut buffer =
        TextBuffer::open_live_read_only(&path).unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(
        buffer.metadata().source_policy(),
        SourceConsistencyPolicy::LiveReadOnly
    );
    assert_eq!(
        buffer.apply_edit(ByteOffset::ZERO, ByteOffset::ZERO, "x"),
        Err(BufferError::ReadOnlySource)
    );
    assert_eq!(buffer.save(), Err(BufferError::ReadOnlySource));
}
