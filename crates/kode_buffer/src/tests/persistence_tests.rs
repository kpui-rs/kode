// @author kongweiguang

//! Disk persistence, external change, and recovery tests.

use std::fs;

use super::{MIB, TempDir, write_ascii};
use crate::{
    BufferError, BufferStrategy, ByteOffset, DocumentId, ExternalChange, LineEnding,
    SaveFaultPoint, SaveFaults, SaveOutcome, TextBuffer,
};

#[test]
fn save_faults_respect_commit_boundary_and_preserve_encoding_and_wal() {
    let directory = TempDir::new();
    let path = directory.file("atomic.txt");
    fs::write(&path, b"original").unwrap_or_else(|error| panic!("{error}"));
    let id = DocumentId::new(701);
    let mut buffer = TextBuffer::open_with_id(&path, id).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(8), "changed")
        .unwrap_or_else(|error| panic!("{error}"));
    let journal = buffer
        .recovery_path()
        .unwrap_or_default()
        .unwrap_or_default();
    let error = buffer
        .save_with_hooks(&SaveFaults::at(SaveFaultPoint::BeforeWrite))
        .err();
    assert_eq!(error, Some(BufferError::IoFailure));
    assert_eq!(fs::read(&path).unwrap_or_default(), b"original");
    assert!(buffer.is_dirty());
    assert!(journal.exists());
    assert!(!directory.file(".atomic.txt.kode-701.tmp").exists());

    let pending = buffer
        .save_with_hooks(&SaveFaults::at(SaveFaultPoint::AfterReplaceBeforeRemap))
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(pending, SaveOutcome::CommittedRemapPending { .. }));
    assert_eq!(fs::read(&path).unwrap_or_default(), b"changed");
    assert_eq!(buffer.read_text().unwrap_or_default(), "changed");
    assert!(journal.exists());
    buffer
        .retry_remap()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(!journal.exists());
    assert!(!buffer.is_remap_pending());

    let eol_path = directory.file("bom-crlf.txt");
    fs::write(&eol_path, b"\xef\xbb\xbffirst\r\nsecond\r\n")
        .unwrap_or_else(|error| panic!("{error}"));
    let mut eol = TextBuffer::open(&eol_path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(eol.metadata().line_ending(), LineEnding::CrLf);
    eol.apply_edit(ByteOffset(7), ByteOffset(7), "new\n")
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        eol.save().unwrap_or_else(|error| panic!("{error}")),
        SaveOutcome::Committed { .. }
    ));
    assert_eq!(
        fs::read(&eol_path).unwrap_or_default(),
        b"\xef\xbb\xbffirst\r\nnew\r\nsecond\r\n"
    );
    let eol_journal = eol.recovery_path().unwrap_or_default().unwrap_or_default();
    assert!(!eol_journal.exists());
}

#[test]
fn binary_protection_and_external_change_conflicts_are_controlled() {
    let directory = TempDir::new();
    let binary_path = directory.file("binary.dat");
    fs::write(&binary_path, [b'o', b'k', 0, 0xff]).unwrap_or_else(|error| panic!("{error}"));
    let mut binary = TextBuffer::open(&binary_path).unwrap_or_else(|error| panic!("{error}"));
    assert!(binary.metadata().is_binary_protected());
    assert_eq!(
        binary.apply_edit(ByteOffset::ZERO, ByteOffset::ZERO, "x"),
        Err(BufferError::ContentProtected)
    );
    assert_eq!(binary.save(), Err(BufferError::ContentProtected));

    let path = directory.file("external.txt");
    fs::write(&path, "clean").unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = TextBuffer::open_with_id(&path, DocumentId::new(702))
        .unwrap_or_else(|error| panic!("{error}"));
    fs::write(&path, "reloaded").unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        buffer
            .check_external_change()
            .unwrap_or(ExternalChange::Unchanged),
        ExternalChange::Reloaded { .. }
    ));
    assert_eq!(buffer.read_text().unwrap_or_default(), "reloaded");
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(8), "local")
        .unwrap_or_else(|error| panic!("{error}"));
    fs::write(&path, "outside").unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        buffer
            .check_external_change()
            .unwrap_or(ExternalChange::Unchanged),
        ExternalChange::Conflict { .. }
    ));
    assert_eq!(buffer.read_text().unwrap_or_default(), "local");
    assert_eq!(buffer.save(), Err(BufferError::ExternalConflict));
    assert_eq!(fs::read(path).unwrap_or_default(), b"outside");
}

#[test]
fn truncating_a_live_paged_file_returns_an_error_without_dereferencing_a_view() {
    let directory = TempDir::new();
    let path = directory.file("truncate.txt");
    write_ascii(&path, 32 * MIB);
    let buffer = TextBuffer::open_live_read_only(&path).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(buffer.strategy(), BufferStrategy::PagedReadOnlyMmap);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .and_then(|file| file.set_len(0))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        buffer.read_range(ByteOffset(32 * MIB - 1), ByteOffset(32 * MIB)),
        Err(BufferError::IoFailure)
    );
}

#[test]
fn recovery_journal_replays_the_last_complete_edit_snapshot() {
    let directory = TempDir::new();
    let path = directory.file("recovery.txt");
    fs::write(&path, "before").unwrap_or_else(|error| panic!("{error}"));
    let id = DocumentId::new(703);
    let mut buffer = TextBuffer::open_with_id(&path, id).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(6), "你好🦀\r\nrecovered")
        .unwrap_or_else(|error| panic!("{error}"));
    let expected = buffer.read_text().unwrap_or_default();
    drop(buffer);
    let recovered =
        TextBuffer::open_recovering(&path, id).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(recovered.read_text().unwrap_or_default(), expected);
    assert!(recovered.is_dirty());
}
