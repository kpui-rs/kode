// @author kongweiguang
#![deny(unsafe_code)]

//! Shared deterministic fixtures for the KODEJ03 fault-injection matrix.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::buffer::piece_table::PieceTable;
use crate::{ByteOffset, DocumentId, Edit};

use super::delta::encode_delta_payload;
use super::frame::{
    HEADER_BYTES, KIND_CHECKPOINT, KIND_TX_SHARD, MAX_FRAME_PAYLOAD_USIZE, RECORD_HEADER_BYTES,
    decode_record_header, encode_header, write_payload_shards,
};
use super::scan::{ScanReport, scan_file};
use super::status::{JournalStatus, StatusError};
use super::{journal_path, load_wal};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

pub(super) struct TempDir(PathBuf);

impl TempDir {
    pub(super) fn new() -> Self {
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-j03-tests-{}-{serial}", std::process::id()));
        ok(fs::create_dir_all(&path));
        Self(path)
    }

    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

pub(super) fn io_err<T: std::fmt::Debug>(result: io::Result<T>) -> io::Error {
    match result {
        Ok(value) => panic!("expected an I/O error, got {value:?}"),
        Err(error) => error,
    }
}

pub(super) fn status_of(error: &io::Error) -> Option<JournalStatus> {
    error
        .get_ref()?
        .downcast_ref::<StatusError>()
        .map(|status| status.0)
}

pub(super) fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        ok(fs::create_dir_all(parent));
    }
    ok(fs::write(path, bytes));
}

pub(super) fn read(path: &Path) -> Vec<u8> {
    ok(fs::read(path))
}

pub(super) fn flip(path: &Path, offset: usize) {
    let mut bytes = read(path);
    bytes[offset] ^= 0xFF;
    write(path, &bytes);
}

pub(super) fn scan(path: &Path) -> ScanReport {
    let file = ok(File::open(path));
    ok(scan_file(&file, None))
}

pub(super) fn spans(bytes: &[u8]) -> Vec<(usize, usize)> {
    let mut output = Vec::new();
    let mut at = HEADER_BYTES;
    while at < bytes.len() {
        let mut raw = [0_u8; RECORD_HEADER_BYTES];
        raw.copy_from_slice(&bytes[at..at + RECORD_HEADER_BYTES]);
        let header = ok(decode_record_header(&raw, at as u64));
        let payload = ok(usize::try_from(header.payload_len));
        let end = at + RECORD_HEADER_BYTES + payload + 4;
        output.push((at, end));
        at = end;
    }
    output
}

pub(super) fn delta(start: u64, end: u64, text: &str) -> Vec<u8> {
    ok(encode_delta_payload(&[Edit::new(
        ByteOffset(start),
        ByteOffset(end),
        text,
    )]))
}

pub(super) fn append_group(
    bytes: &mut Vec<u8>,
    kind: u8,
    doc_rev: u64,
    group_id: u64,
    first_seq: u64,
    payload: &[u8],
) -> u64 {
    let shards = if payload.is_empty() {
        1
    } else {
        payload.len().div_ceil(MAX_FRAME_PAYLOAD_USIZE)
    };
    ok(write_payload_shards(
        bytes, kind, doc_rev, group_id, first_seq, payload,
    ));
    first_seq + shards as u64
}

pub(super) fn load_text(doc: &Path, id: DocumentId, base: &str) -> (String, u64) {
    let mut table = ok(PieceTable::from_text(base));
    let revision = ok(load_wal(doc, id, None, &mut table));
    let text = ok(table.read_text());
    (text, revision.map_or(0, |value| value.raw()))
}

pub(super) fn fail_replace(
    _: &Path,
    _: &Path,
    _: Option<crate::buffer::mmap_paged::FileFingerprint>,
) -> io::Result<Option<PathBuf>> {
    Err(io::Error::other("injected checkpoint replacement failure"))
}

pub(super) fn large_case(
    id: DocumentId,
    corrupt_shard: Option<usize>,
) -> (TempDir, PathBuf, PathBuf, String) {
    let directory = TempDir::new();
    let doc = directory.file("doc.txt");
    let journal = ok(journal_path(&doc, id));
    let huge = format!("{}END", "x".repeat(2 * 1024 * 1024 + 123));
    let mut bytes = encode_header(None).to_vec();
    let mut seq = append_group(&mut bytes, KIND_CHECKPOINT, 1, 1, 1, b"base");
    seq = append_group(&mut bytes, KIND_TX_SHARD, 2, 2, seq, &delta(0, 4, &huge));
    let _ = seq;
    write(&journal, &bytes);
    if let Some(shard) = corrupt_shard {
        let spans = spans(&bytes);
        flip(&journal, spans[1 + shard].0 + RECORD_HEADER_BYTES);
    }
    (directory, doc, journal, huge)
}
