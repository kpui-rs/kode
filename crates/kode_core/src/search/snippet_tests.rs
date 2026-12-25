// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic unit tests for worker snippet clamping, SHA-256 CAS, and replace planning.

use super::super::sha256::content_digest_256;
use super::*;

fn hex_digest(bytes: &[u8]) -> String {
    let digest = content_digest_256(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[test]
fn sha256_matches_fips_180_4_vectors() {
    assert_eq!(
        hex_digest(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hex_digest(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex_digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn minified_100kb_line_clamps_on_utf8_boundaries_without_panic() {
    let prefix = "x".repeat(50_000);
    let cjk_pad = "中文🚀".repeat(8_000);
    let needle = "TARGET_TOKEN_你好";
    let suffix = "y".repeat(20_000);
    let line = format!("{prefix}{cjk_pad}{needle}{suffix}");
    assert!(line.len() > 100_000);

    let start = line.find(needle).unwrap_or_else(|| panic!("needle missing"));
    let end = start + needle.len();
    let (snippet, range) = extract_clamped_snippet(&line, start, end);
    assert!(snippet.chars().count() <= MAX_SNIPPET_CHARS);
    assert!(snippet.is_char_boundary(range.start));
    assert!(snippet.is_char_boundary(range.end));
    assert_eq!(&snippet[range], needle);

    // Deliberately pass mid-codepoint offsets into CJK/emoji text to ensure no panic.
    let mid_start = start.saturating_add(1);
    let mid_end = end.saturating_sub(1);
    let (safe_snippet, safe_range) = extract_clamped_snippet(&line, mid_start, mid_end);
    assert!(safe_snippet.chars().count() <= MAX_SNIPPET_CHARS);
    assert!(safe_snippet.is_char_boundary(safe_range.start));
    assert!(safe_snippet.is_char_boundary(safe_range.end));
}

#[test]
fn cas_snapshot_detects_external_same_length_modification() {
    let initial = b"fn run() { let a = 123; }\n";
    let snap = CasFileSnapshot::from_bytes(initial, 1000);
    assert!(snap.matches_bytes(initial));
    assert!(!snap.matches_bytes(b"fn run() { let a = 456; }\n"));
    assert!(!snap.matches_bytes(b"fn run() { let a = 12; }\n"));
}

#[test]
fn global_replace_planner_protects_dirty_and_bypasses_cas_for_untitled() {
    let disk = b"hello old world";
    let cas = CasFileSnapshot::from_bytes(disk, 42);
    // Untitled skips CAS even without a snapshot or disk bytes.
    assert_eq!(
        GlobalReplacePlanner::classify_target(ReplaceTargetState::Untitled, None, None),
        ReplacePlanDecision::ApplyInMemoryUntitled
    );
    // Dirty open file is diverted to conflict review.
    assert_eq!(
        GlobalReplacePlanner::classify_target(
            ReplaceTargetState::OpenDirty,
            Some(cas),
            Some(disk)
        ),
        ReplacePlanDecision::DivertDirtyConflict
    );
    // Clean open file applies with CAS and schedules reload.
    assert_eq!(
        GlobalReplacePlanner::classify_target(
            ReplaceTargetState::OpenClean,
            Some(cas),
            Some(disk)
        ),
        ReplacePlanDecision::ApplyDiskWithCas {
            reload_open_buffer: true
        }
    );
    // Closed file applies with CAS and needs no reload.
    assert_eq!(
        GlobalReplacePlanner::classify_target(ReplaceTargetState::Closed, Some(cas), Some(disk)),
        ReplacePlanDecision::ApplyDiskWithCas {
            reload_open_buffer: false
        }
    );
    // External modification triggers CAS skip.
    assert_eq!(
        GlobalReplacePlanner::classify_target(
            ReplaceTargetState::OpenClean,
            Some(cas),
            Some(b"hello new world")
        ),
        ReplacePlanDecision::SkipExternalModified
    );
}

#[test]
fn search_constants_and_worker_thread_bounds_match_spec() {
    assert_eq!(MAX_SNIPPET_CHARS, 240);
    assert_eq!(MAX_GLOBAL_SEARCH_FILE_BYTES, 16 * 1024 * 1024);
    assert_eq!(MAX_GLOBAL_SEARCH_DISPLAY_HITS, 50_000);
    assert_eq!(SEARCH_DELAY_MS, 300);
    assert_eq!(BROWSE_DELAY_MS, 75);
    assert_eq!(SEARCH_STREAM_BATCH_HITS, 200);
    assert_eq!(SEARCH_STREAM_FLUSH_MS, 16);
    let threads = worker_thread_count();
    assert!((1..=8).contains(&threads));
}
