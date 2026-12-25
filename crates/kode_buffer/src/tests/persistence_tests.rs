// @author kongweiguang
#![deny(unsafe_code)]

//! Disk persistence, external change, and recovery tests.

use std::fs;

use super::{MIB, TempDir, write_ascii};
use crate::{
    BufferError, BufferStrategy, ByteOffset, DocumentId, ExternalChange, LineEnding,
    SaveFaultPoint, SaveFaults, SaveOutcome, TextBuffer, TextEncoding,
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
    let aborted = buffer
        .save_with_hooks(&SaveFaults::at(SaveFaultPoint::BeforeWrite))
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        aborted,
        SaveOutcome::Aborted {
            phase: crate::SavePhase::Writing,
            error: BufferError::IoFailure
        }
    ));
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
        b"\xef\xbb\xbffirst\r\nnew\nsecond\r\n"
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
    assert!(matches!(
        buffer.save(),
        Ok(SaveOutcome::Aborted {
            phase: crate::SavePhase::Conflict,
            error: BufferError::ExternalConflict
        })
    ));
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

#[test]
fn delta_wal_is_compact_and_ignores_a_truncated_tail_checksum() {
    let directory = TempDir::new();
    let path = directory.file("delta.txt");
    fs::write(&path, "abc").unwrap_or_else(|error| panic!("{error}"));
    let id = DocumentId::new(704);
    let mut buffer = TextBuffer::open_with_id(&path, id).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(1), "A")
        .unwrap_or_else(|error| panic!("{error}"));
    let journal = buffer
        .recovery_path()
        .unwrap_or_default()
        .unwrap_or_default();
    let header_bytes = 52_u64;
    let first_record_end = fs::metadata(&journal)
        .unwrap_or_else(|error| panic!("{error}"))
        .len();
    assert!(first_record_end > header_bytes);
    assert!(first_record_end - header_bytes <= 256);
    buffer
        .apply_edit(ByteOffset(1), ByteOffset(2), "B")
        .unwrap_or_else(|error| panic!("{error}"));
    // The worker is asynchronous; flush before deliberately truncating its tail.
    buffer
        .flush_recovery()
        .unwrap_or_else(|error| panic!("{error}"));
    let total = fs::metadata(&journal)
        .unwrap_or_else(|error| panic!("{error}"))
        .len();
    drop(buffer);
    fs::OpenOptions::new()
        .write(true)
        .open(&journal)
        .and_then(|file| file.set_len(total - 4))
        .unwrap_or_else(|error| panic!("{error}"));
    let recovered =
        TextBuffer::open_recovering(&path, id).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(recovered.read_text().unwrap_or_default(), "Abc");
    assert_eq!(recovered.revision().raw(), 1);
}

#[test]
fn concurrent_edits_after_save_snapshot_remain_dirty_and_recoverable() {
    let directory = TempDir::new();
    let path = directory.file("concurrent.txt");
    fs::write(&path, "a").unwrap_or_else(|error| panic!("{error}"));
    let id = DocumentId::new(705);
    let mut buffer = TextBuffer::open_with_id(&path, id).unwrap_or_else(|error| panic!("{error}"));
    for _ in 0..100 {
        buffer
            .apply_edit(ByteOffset(0), ByteOffset(1), "a")
            .unwrap_or_else(|error| panic!("{error}"));
    }
    assert_eq!(buffer.revision().raw(), 100);
    let session = buffer
        .begin_save()
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(1), "b")
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(1), "c")
        .unwrap_or_else(|error| panic!("{error}"));
    let completion = session.publish(&SaveFaults::default());
    let result = buffer
        .complete_save(completion)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(result, SaveOutcome::Committed { .. }));
    assert_eq!(buffer.saved_revision().raw(), 100);
    assert_eq!(buffer.revision().raw(), 102);
    assert!(buffer.is_dirty());
    assert_eq!(fs::read(&path).unwrap_or_default(), b"a");
    drop(buffer);
    let recovered =
        TextBuffer::open_recovering(&path, id).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(recovered.read_text().unwrap_or_default(), "c");
    assert_eq!(recovered.revision().raw(), 102);
}

#[test]
fn directory_sync_failure_keeps_committed_snapshot_and_concurrent_edits() {
    let directory = TempDir::new();
    let path = directory.file("uncertain.txt");
    fs::write(&path, b"start").unwrap_or_else(|error| panic!("{error}"));
    let id = DocumentId::new(706);
    let mut buffer = TextBuffer::open_with_id(&path, id).unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(5), "saved")
        .unwrap_or_else(|error| panic!("{error}"));
    let journal = buffer
        .recovery_path()
        .unwrap_or_default()
        .unwrap_or_default();
    let session = buffer
        .begin_save()
        .unwrap_or_else(|error| panic!("{error}"));
    buffer
        .apply_edit(ByteOffset(5), ByteOffset(5), "-newer")
        .unwrap_or_else(|error| panic!("{error}"));
    let completion = session.publish(&SaveFaults::at(SaveFaultPoint::AfterReplaceBeforeDirSync));
    let result = buffer
        .complete_save(completion)
        .unwrap_or_else(|error| panic!("{error}"));
    let SaveOutcome::CommittedDurabilityUncertain {
        saved_revision,
        current_revision,
        dirty,
    } = result
    else {
        panic!("replacement should report uncertain directory durability");
    };
    assert_eq!(fs::read(&path).unwrap_or_default(), b"saved");
    assert_eq!(buffer.read_text().unwrap_or_default(), "saved-newer");
    assert_eq!(saved_revision, buffer.saved_revision());
    assert_eq!(current_revision, buffer.revision());
    assert!(saved_revision.raw() < current_revision.raw());
    assert!(dirty);
    assert!(buffer.is_dirty());
    assert!(buffer.is_remap_pending());
    assert!(journal.exists());
}

#[test]
fn new_file_save_refuses_a_target_created_after_snapshot() {
    let directory = TempDir::new();
    let path = directory.file("new-file.txt");
    let mut buffer = TextBuffer::create(&path, "local").unwrap_or_else(|error| panic!("{error}"));
    let session = buffer
        .begin_save()
        .unwrap_or_else(|error| panic!("{error}"));
    fs::write(&path, "external").unwrap_or_else(|error| panic!("{error}"));
    let completion = session.publish(&SaveFaults::default());
    let result = buffer
        .complete_save(completion)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        result,
        SaveOutcome::Aborted {
            phase: crate::SavePhase::Conflict,
            error: BufferError::ExternalConflict
        }
    ));
    assert_eq!(fs::read(path).unwrap_or_default(), b"external");
}

#[test]
fn all_supported_encodings_round_trip_bytes_and_mixed_line_endings() {
    let directory = TempDir::new();
    let fixtures = [
        (TextEncoding::Utf8, "first\r\nsecond\nthird\r\n", false),
        (TextEncoding::Utf8, "first\r\nsecond\nthird\r\n", true),
        (TextEncoding::Utf16Le, "first\r\nsecond\nthird\r\n", true),
        (TextEncoding::Utf16Be, "first\r\nsecond\nthird\r\n", true),
        (TextEncoding::Gbk, "中文\r\nsecond\n第三\r\n", false),
        (TextEncoding::Gb18030, "中文😀\r\nsecond\n第三\r\n", false),
        (TextEncoding::ShiftJis, "日本語\r\nsecond\n最後\r\n", false),
    ];
    for (index, (encoding, text, bom)) in fixtures.into_iter().enumerate() {
        let path = directory.file(&format!("encoded-{index}.txt"));
        let bytes = encode_fixture(text, encoding, bom);
        fs::write(&path, &bytes).unwrap_or_else(|error| panic!("{error}"));
        let mut buffer = TextBuffer::open_with_encoding(&path, encoding)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(buffer.read_text().unwrap_or_default(), text);
        assert_eq!(buffer.metadata().has_bom(), bom);
        let first = text.chars().next().unwrap_or(' ');
        buffer
            .apply_edit(
                ByteOffset(0),
                ByteOffset(first.len_utf8() as u64),
                &first.to_string(),
            )
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(matches!(
            buffer.save().unwrap_or_else(|error| panic!("{error}")),
            SaveOutcome::Committed { .. }
        ));
        assert_eq!(fs::read(path).unwrap_or_default(), bytes, "{encoding:?}");
    }
}

#[test]
fn legacy_encoding_save_rejects_unmappable_characters_without_replacing_source() {
    let directory = TempDir::new();
    let path = directory.file("sjis.txt");
    let original = encode_fixture("日本語\r\n", TextEncoding::ShiftJis, false);
    fs::write(&path, &original).unwrap_or_else(|error| panic!("{error}"));
    let mut buffer = TextBuffer::open_with_encoding(&path, TextEncoding::ShiftJis)
        .unwrap_or_else(|error| panic!("{error}"));
    let end = buffer.len();
    buffer
        .apply_edit(ByteOffset(end), ByteOffset(end), "🦀")
        .unwrap_or_else(|error| panic!("{error}"));
    let result = buffer.save().unwrap_or_else(|error| panic!("{error}"));
    assert!(matches!(
        result,
        SaveOutcome::Aborted {
            error: BufferError::UnmappableCharacter,
            ..
        }
    ));
    assert_eq!(fs::read(path).unwrap_or_default(), original);
}

#[test]
fn binary_probe_8k_nul_boundary_and_16mib_large_file_guard() {
    let directory = TempDir::new();

    let nul_inside = directory.file("nul_at_8191.bin");
    let mut inside_bytes = vec![b'a'; 8192];
    inside_bytes[8191] = 0;
    fs::write(&nul_inside, &inside_bytes).unwrap_or_else(|error| panic!("{error}"));
    let mut protected =
        TextBuffer::open(&nul_inside).unwrap_or_else(|error| panic!("{error}"));
    assert!(protected.metadata().is_binary_protected());
    assert_eq!(
        protected.apply_edit(ByteOffset::ZERO, ByteOffset::ZERO, "x"),
        Err(BufferError::ContentProtected)
    );
    assert_eq!(protected.save(), Err(BufferError::ContentProtected));

    let large_path = directory.file("large_16mib.txt");
    let target_len = 16 * MIB + 1;
    write_ascii(&large_path, target_len);
    let large = TextBuffer::open(&large_path).unwrap_or_else(|error| panic!("{error}"));
    assert!(!large.metadata().is_binary_protected());
    assert_eq!(large.len(), target_len);
    let cancel = crate::CancelToken::new();
    let regex = crate::SearchQuery::Regex {
        pattern: "a+".to_owned(),
        case_sensitive: true,
    };
    let res = regex.find_all_checked(&large, large.revision(), &cancel);
    assert!(
        matches!(
            res,
            Err(crate::search::SearchError::RegexSizeLimitExceeded { .. })
        ),
        "expected bounded regex guard on 16 MiB+ file, got {res:?}"
    );
}

/// Produces fixture bytes using the same documented encoding rules as the file saver.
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
