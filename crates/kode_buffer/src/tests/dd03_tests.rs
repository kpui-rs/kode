// @author kongweiguang
#![deny(unsafe_code)]

//! DD-03 regression tests: streaming EOL/encoding/BOM save, streaming disk fingerprint,
//! reopen with encoding, and semantic `UndoTree` grouping/amend/provisional primitives.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::{
    BufferError, ByteOffset, EditTransaction, EncodingSpec, ExternalReloadKind, LineEnding,
    SaveOutcome, TextBuffer, TextEncoding, UndoTree, check_external_change, stamp_file_bytes,
    stamp_file_streaming,
};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-dd03-{label}-{}-{id}",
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

/// Proves switching `line_ending` metadata and saving must rewrite actual disk bytes.
#[test]
fn set_line_ending_then_save_converts_disk_bytes_lf_to_crlf_and_back() {
    let dir = TempDir::new("eol-save");
    let path = dir.0.join("sample.txt");
    fs::write(&path, "alpha\nbeta\ngamma\n").unwrap_or_else(|e| panic!("{e}"));

    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(buffer.metadata().line_ending(), LineEnding::Lf);

    buffer.set_line_ending(LineEnding::CrLf);
    assert!(matches!(
        buffer.save().unwrap_or_else(|e| panic!("{e}")),
        SaveOutcome::Committed { .. }
    ));
    assert_eq!(
        fs::read(&path).unwrap_or_else(|e| panic!("{e}")),
        b"alpha\r\nbeta\r\ngamma\r\n"
    );

    let reopened = TextBuffer::open(&path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reopened.metadata().line_ending(), LineEnding::CrLf);

    buffer.set_line_ending(LineEnding::Lf);
    assert!(matches!(
        buffer.save().unwrap_or_else(|e| panic!("{e}")),
        SaveOutcome::Committed { .. }
    ));
    assert_eq!(
        fs::read(&path).unwrap_or_else(|e| panic!("{e}")),
        b"alpha\nbeta\ngamma\n"
    );
}

/// Verifies CRLF split cleanly across the 64 KiB streaming chunk seam during save.
#[test]
fn streaming_eol_conversion_handles_chunk_boundary_crlf_split() {
    let dir = TempDir::new("eol-seam");
    let path = dir.0.join("seam.txt");
    let mut text = "a".repeat(65_535);
    text.push_str("\r\nend\r\n");
    fs::write(&path, text.as_bytes()).unwrap_or_else(|e| panic!("{e}"));

    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|e| panic!("{e}"));
    buffer.set_line_ending(LineEnding::Lf);
    assert!(matches!(
        buffer.save().unwrap_or_else(|e| panic!("{e}")),
        SaveOutcome::Committed { .. }
    ));
    let saved = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(!saved.contains('\r'));
    assert!(saved.ends_with("a\nend\n"));
}

/// Ensures `convert_line_ending_with_undo` converts bytes + metadata and round-trips via Ctrl+Z.
#[test]
fn convert_line_ending_with_undo_reverts_bytes_and_metadata() {
    let dir = TempDir::new("eol-undo");
    let path = dir.0.join("doc.txt");
    fs::write(&path, "one\ntwo\nthree\n").unwrap_or_else(|e| panic!("{e}"));

    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|e| panic!("{e}"));
    let mut undo = UndoTree::new();
    assert!(
        buffer
            .convert_line_ending_with_undo(&mut undo, LineEnding::CrLf)
            .unwrap_or_else(|e| panic!("{e}"))
    );
    assert_eq!(buffer.metadata().line_ending(), LineEnding::CrLf);
    assert_eq!(
        buffer.read_text().unwrap_or_default(),
        "one\r\ntwo\r\nthree\r\n"
    );

    assert!(undo.undo(&mut buffer).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(buffer.metadata().line_ending(), LineEnding::Lf);
    assert_eq!(buffer.read_text().unwrap_or_default(), "one\ntwo\nthree\n");

    assert!(undo.redo(&mut buffer).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(buffer.metadata().line_ending(), LineEnding::CrLf);
    assert_eq!(
        buffer.read_text().unwrap_or_default(),
        "one\r\ntwo\r\nthree\r\n"
    );
}

/// Confirms streaming disk fingerprint matches in-memory bytes and handles appends cleanly.
#[test]
fn streaming_fingerprint_matches_bytes_and_detects_external_changes() {
    let dir = TempDir::new("stream-fp");
    let path = dir.0.join("large.log");
    let payload = "0123456789abcdef\n".repeat(12_000);
    fs::write(&path, payload.as_bytes()).unwrap_or_else(|e| panic!("{e}"));

    let streaming = stamp_file_streaming(&path).unwrap_or_else(|e| panic!("{e}"));
    let reference = stamp_file_bytes(payload.as_bytes(), streaming.modified_ns);
    assert_eq!(streaming, reference);

    let spec = EncodingSpec::default();
    assert_eq!(
        check_external_change(&path, &streaming, false, spec).unwrap_or_else(|e| panic!("{e}")),
        ExternalReloadKind::Unchanged
    );

    let mut appended = payload;
    appended.push_str("tail-line\n");
    fs::write(&path, appended.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        check_external_change(&path, &streaming, false, spec).unwrap_or_else(|e| panic!("{e}")),
        ExternalReloadKind::AppendedTail("tail-line\n".to_owned())
    );
}

/// Ensures `reopen_with_encoding` re-decodes disk bytes and invalidates stale undo history.
#[test]
fn reopen_with_encoding_redecodes_and_rejects_stale_undo() {
    let dir = TempDir::new("reopen");
    let path = dir.0.join("legacy.txt");
    let (gb_bytes, _, had_err) = encoding_rs::GB18030.encode("hello world");
    assert!(!had_err);
    fs::write(&path, gb_bytes.as_ref()).unwrap_or_else(|e| panic!("{e}"));

    let mut buffer = TextBuffer::open(&path).unwrap_or_else(|e| panic!("{e}"));
    let mut undo = UndoTree::new();
    let tx = EditTransaction::single(buffer.revision(), ByteOffset::ZERO, ByteOffset::ZERO, "!");
    undo.apply(&mut buffer, tx).unwrap_or_else(|e| panic!("{e}"));

    buffer
        .reopen_with_encoding(TextEncoding::Gb18030)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(buffer.metadata().encoding(), TextEncoding::Gb18030);
    assert_eq!(buffer.read_text().unwrap_or_default(), "hello world");
    assert!(!buffer.is_dirty());
    assert_eq!(undo.undo(&mut buffer), Err(BufferError::StaleHistory));
}

/// Tests `seal_group`, `commit_atomic_non_coalescing`, `amend_last_transaction`, and `provisional`.
#[test]
fn undo_tree_seal_non_coalescing_amend_and_provisional_rollback() {
    let mut buffer = TextBuffer::new("fn main() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let mut undo = UndoTree::new();
    undo.set_coalescing_window(Duration::from_secs(60));

    // Two IME commits within the coalescing window must never merge.
    let ime1 = EditTransaction::single(buffer.revision(), ByteOffset(11), ByteOffset(11), "a");
    undo.commit_atomic_non_coalescing(&mut buffer, ime1)
        .unwrap_or_else(|e| panic!("{e}"));
    let ime2 = EditTransaction::single(buffer.revision(), ByteOffset(12), ByteOffset(12), "b");
    undo.commit_atomic_non_coalescing(&mut buffer, ime2)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(undo.undo_depth(), 2);

    // seal_group blocks coalescing across adjacent plain typing.
    let t1 = EditTransaction::single(buffer.revision(), ByteOffset(13), ByteOffset(13), "c");
    undo.apply(&mut buffer, t1).unwrap_or_else(|e| panic!("{e}"));
    undo.seal_group();
    let t2 = EditTransaction::single(buffer.revision(), ByteOffset(14), ByteOffset(14), "d");
    undo.apply(&mut buffer, t2).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(undo.undo_depth(), 4);

    // Amend folds an async auto-import at byte 0 into the same undo step as completion text.
    let completion =
        EditTransaction::single(buffer.revision(), ByteOffset(15), ByteOffset(15), "e");
    undo.commit_atomic_non_coalescing(&mut buffer, completion)
        .unwrap_or_else(|e| panic!("{e}"));
    let depth_after_completion = undo.undo_depth();
    let auto_import = EditTransaction::single(
        buffer.revision(),
        ByteOffset::ZERO,
        ByteOffset::ZERO,
        "use std::fmt;\n",
    );
    undo.amend_last_transaction(&mut buffer, auto_import)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(undo.undo_depth(), depth_after_completion);
    assert_eq!(
        buffer.read_text().unwrap_or_default(),
        "use std::fmt;\nfn main() {abcde}\n"
    );
    assert!(undo.undo(&mut buffer).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(buffer.read_text().unwrap_or_default(), "fn main() {abcd}\n");
    assert!(undo.redo(&mut buffer).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(
        buffer.read_text().unwrap_or_default(),
        "use std::fmt;\nfn main() {abcde}\n"
    );

    // Provisional live rename preview rolls back with zero residue.
    let stable_text = buffer.read_text().unwrap_or_default();
    let stable_depth = undo.undo_depth();
    undo.begin_provisional();
    assert!(undo.in_provisional());
    let rename = EditTransaction::single(buffer.revision(), ByteOffset(17), ByteOffset(21), "run");
    undo.apply(&mut buffer, rename)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(buffer.read_text().unwrap_or_default().contains("fn run()"));
    assert!(
        undo.rollback_provisional(&mut buffer)
            .unwrap_or_else(|e| panic!("{e}"))
    );
    assert!(!undo.in_provisional());
    assert_eq!(undo.undo_depth(), stable_depth);
    assert_eq!(buffer.read_text().unwrap_or_default(), stable_text);
}
