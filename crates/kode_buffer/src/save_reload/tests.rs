// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for atomic save, append fast-path reload, dirty conflicts,
//! encoding/line-ending round-trips, and backup directory locking.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::buffer::{LineEnding, TextEncoding};

fn temp_dir(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kode_save_reload_{label}_{}_{nonce}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn encoding_and_line_ending_round_trip_matrix() {
    let sample = "alpha\nbeta\r\ngamma\n";
    let cases = [
        (TextEncoding::Utf8, false, LineEnding::Lf),
        (TextEncoding::Utf8, true, LineEnding::CrLf),
        (TextEncoding::Utf16Le, true, LineEnding::Lf),
        (TextEncoding::Utf16Be, true, LineEnding::CrLf),
        (TextEncoding::Utf8, false, LineEnding::Cr),
    ];
    for (encoding, has_bom, line_ending) in cases {
        let spec = EncodingSpec {
            encoding,
            has_bom,
            line_ending,
        };
        let encoded = encode_text(sample, spec).unwrap_or_else(|e| panic!("encode failed: {e}"));
        let forced = if has_bom {
            None
        } else {
            Some((encoding, false))
        };
        let (decoded, detected) =
            decode_bytes(&encoded, forced).unwrap_or_else(|e| panic!("decode failed: {e}"));
        assert_eq!(detected.encoding, encoding);
        assert_eq!(detected.has_bom, has_bom);
        assert_eq!(detected.line_ending, line_ending);
        assert!(decoded.contains("alpha") && decoded.contains("beta") && decoded.contains("gamma"));
    }

    // Odd-length UTF-16 must fail cleanly without panicking.
    assert!(matches!(
        decode_bytes(&[0xFF, 0xFE, 0x41], None),
        Err(SaveReloadError::InvalidEncoding(_))
    ));
}

#[test]
fn save_atomic_replaces_target_and_detects_append_full_conflict_and_missing() {
    let dir = temp_dir("atomic");
    let path = dir.join("note.log");
    let spec = EncodingSpec::default();

    let saved = save_atomic(&path, "line1\n", spec).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved.written_bytes, 6);
    assert_eq!(
        fs::read_to_string(&path).unwrap_or_default(),
        "line1\n".to_owned()
    );

    // Unchanged check.
    assert_eq!(
        check_external_change(&path, &saved.stamp, false, spec).unwrap_or_else(|e| panic!("{e}")),
        ExternalReloadKind::Unchanged
    );

    // Append fast-path returns strictly the appended tail.
    let _ = fs::write(&path, "line1\nline2\n");
    assert_eq!(
        check_external_change(&path, &saved.stamp, false, spec).unwrap_or_else(|e| panic!("{e}")),
        ExternalReloadKind::AppendedTail("line2\n".to_owned())
    );

    // Dirty buffer refuses silent reload.
    assert_eq!(
        check_external_change(&path, &saved.stamp, true, spec).unwrap_or_else(|e| panic!("{e}")),
        ExternalReloadKind::ConflictDirty
    );

    // Full rewrite triggers FullReload.
    let _ = fs::write(&path, "replaced\r\n");
    match check_external_change(&path, &saved.stamp, false, spec).unwrap_or_else(|e| panic!("{e}"))
    {
        ExternalReloadKind::FullReload(text, detected) => {
            assert_eq!(text, "replaced\r\n");
            assert_eq!(detected.line_ending, LineEnding::CrLf);
        }
        other => panic!("expected FullReload, got {other:?}"),
    }

    // Deleted file reports MissingOnDisk.
    let _ = fs::remove_file(&path);
    assert_eq!(
        check_external_change(&path, &saved.stamp, false, spec).unwrap_or_else(|e| panic!("{e}")),
        ExternalReloadKind::MissingOnDisk
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn backup_dir_lock_enforces_mutual_exclusion_and_cleans_up_on_drop() {
    let dir = temp_dir("lock");
    let first = BackupDirLock::acquire(&dir).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(
        BackupDirLock::acquire(&dir),
        Err(SaveReloadError::BackupLockContended)
    ));
    let lock_path = first.lock_path().to_path_buf();
    assert!(lock_path.exists());
    drop(first);
    assert!(!lock_path.exists());
    let second = BackupDirLock::acquire(&dir).unwrap_or_else(|e| panic!("{e}"));
    drop(second);
    let _ = fs::remove_dir_all(&dir);
}
