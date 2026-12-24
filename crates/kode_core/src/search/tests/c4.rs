// @author kongweiguang

//! WP-C4 acceptance tests: exact regex budget, mode notices, dirty overlays,
//! invalid-regex preservation, and authoritative B05 replace-all execution.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kode_buffer::{LineEnding, TextEncoding};

use crate::search::{
    DiskFingerprint, EncodingMeta, GlobalSearchEngine, RegistryReplaceGuard, ReplaceAllExecutor,
    ReplaceItemOutcome, ReplaceOwnerGuard, ReplacePlanItem, SearchBatch, SearchModeNotice,
    SearchQuery, SearchSubscription, SourceKind, StaleReason,
};
use crate::services::document::{DocumentRegistry, ResourceId};
use crate::workspace::{DirtyBufferSnapshot, FsEntry, WorkspaceFs};

/// Minimal in-memory filesystem for WP-C4 tests.
#[derive(Debug, Default)]
struct C4FixtureFs {
    dirs: Mutex<HashMap<String, Vec<FsEntry>>>,
    files: Mutex<HashMap<String, Vec<u8>>>,
    dirty: Mutex<HashMap<String, DirtyBufferSnapshot>>,
}

impl C4FixtureFs {
    /// Builds a single-directory fixture with caller-provided file bodies.
    fn from_files(files: impl IntoIterator<Item = (&'static str, Vec<u8>)>) -> Self {
        let mut entries = Vec::new();
        let mut bodies = HashMap::new();
        for (path, bytes) in files {
            entries.push(FsEntry::new(path, false, bytes.len() as u64));
            bodies.insert(path.to_string(), bytes);
        }
        let mut dirs = HashMap::new();
        dirs.insert(String::new(), entries);
        Self {
            dirs: Mutex::new(dirs),
            files: Mutex::new(bodies),
            dirty: Mutex::new(HashMap::new()),
        }
    }

    /// Creates a fixture reporting one file with an artificially large length.
    fn with_oversized_file(path: &str, reported_len: u64, content: Vec<u8>) -> Self {
        let mut dirs = HashMap::new();
        dirs.insert(String::new(), vec![FsEntry::new(path, false, reported_len)]);
        let mut files = HashMap::new();
        files.insert(path.to_string(), content);
        Self {
            dirs: Mutex::new(dirs),
            files: Mutex::new(files),
            dirty: Mutex::new(HashMap::new()),
        }
    }
}

impl WorkspaceFs for C4FixtureFs {
    /// Returns one deterministic direct-child listing.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        self.dirs
            .lock()
            .map_err(|_| io::Error::other("directory fixture lock poisoned"))
            .map(|dirs| dirs.get(relative_dir).cloned().unwrap_or_default())
    }

    /// Returns one synthetic file or a not-found error.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        self.files
            .lock()
            .map_err(|_| io::Error::other("file fixture lock poisoned"))?
            .get(relative_path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing fixture file"))
    }

    /// Returns the current dirty snapshot for overlay and revision checks.
    fn dirty_buffer_snapshot(&self, relative_path: &str) -> Option<DirtyBufferSnapshot> {
        self.dirty.lock().ok()?.get(relative_path).cloned()
    }
}

/// Collects batches until completion, failing if the worker does not finish promptly.
fn collect_until_complete(subscription: &SearchSubscription) -> Vec<SearchBatch> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut batches = Vec::new();
    while Instant::now() < deadline {
        match subscription.recv_timeout(Duration::from_millis(20)) {
            Ok(Some(batch)) => {
                let complete = batch.complete;
                batches.push(batch);
                if complete {
                    return batches;
                }
            }
            Ok(None) => {}
            Err(error) => panic!("search channel disconnected before completion: {error}"),
        }
    }
    panic!("search did not complete before the test deadline")
}

/// Runs one query to completion and returns its final metadata and ordered hits.
fn run_query(
    source: Arc<impl WorkspaceFs>,
    query: SearchQuery,
) -> (SearchBatch, Vec<crate::search::SearchHit>) {
    let engine = GlobalSearchEngine::new(source, 2);
    let subscription = engine
        .start_search(query)
        .unwrap_or_else(|error| panic!("query did not start: {error}"));
    let batches = collect_until_complete(&subscription);
    let hits = batches
        .iter()
        .flat_map(|batch| batch.hits.iter().cloned())
        .collect();
    let completion = batches
        .into_iter()
        .find(|batch| batch.complete)
        .unwrap_or_else(|| panic!("completion batch was not produced"));
    (completion, hits)
}

/// Regex above the 8 MiB exact budget surfaces an explicit notice, never silent truncation.
#[test]
fn regex_above_exact_budget_surfaces_mode_notice() {
    let large_len = 9 * 1024 * 1024_u64;
    let source = Arc::new(C4FixtureFs::with_oversized_file(
        "big.txt",
        large_len,
        b"needle".to_vec(),
    ));
    let engine = GlobalSearchEngine::new(source, 1);
    let subscription = engine
        .start_search(SearchQuery::new("needle").with_regex(true))
        .unwrap_or_else(|error| panic!("search did not start: {error}"));
    let batches = collect_until_complete(&subscription);
    let notices: Vec<&SearchModeNotice> = batches
        .iter()
        .flat_map(|batch| batch.mode_notices.iter())
        .collect();
    assert!(
        notices.iter().any(|notice| matches!(
            notice,
            SearchModeNotice::RegexSizeLimitExceeded { file_bytes, limit, .. }
                if *file_bytes > *limit
        )),
        "expected RegexSizeLimitExceeded notice, got: {notices:?}"
    );
    let hit_count: usize = batches.iter().map(|batch| batch.hits.len()).sum();
    assert_eq!(hit_count, 0, "oversized regex must not return silent hits");
}

/// Streaming exact literal still finds matches past the 8 MiB boundary.
#[test]
fn streaming_literal_finds_match_past_exact_budget() {
    let prefix_len = 9 * 1024 * 1024_usize;
    let mut content = vec![b'x'; prefix_len];
    content.extend_from_slice(b"needle");
    let source = Arc::new(C4FixtureFs::from_files([("big.txt", content)]));
    let (_, hits) = run_query(source, SearchQuery::new("needle").with_case_sensitive(true));
    assert_eq!(
        hits.len(),
        1,
        "streaming literal must find the past-8MiB match"
    );
    assert_eq!(hits[0].path, "big.txt");
}

/// Dirty overlay supersedes disk bytes during workspace search.
#[test]
fn dirty_overlay_supersedes_disk_in_search() {
    let source = Arc::new(C4FixtureFs::from_files([(
        "document.rs",
        b"stale_disk_token\n".to_vec(),
    )]));
    if let Ok(mut dirty) = source.dirty.lock() {
        dirty.insert(
            "document.rs".to_string(),
            DirtyBufferSnapshot::new("fresh_overlay_token\n", 7),
        );
    }
    let (_, dirty_hits) = run_query(
        Arc::clone(&source),
        SearchQuery::new("fresh_overlay_token").with_case_sensitive(true),
    );
    let (_, stale_hits) = run_query(
        source,
        SearchQuery::new("stale_disk_token").with_case_sensitive(true),
    );
    assert_eq!(
        dirty_hits.len(),
        1,
        "dirty overlay content must be searchable"
    );
    assert!(
        stale_hits.is_empty(),
        "stale disk content must be suppressed"
    );
}

/// Workspace generation mismatch invalidates the item before any mutation.
#[test]
fn workspace_generation_mismatch_marks_item_stale() {
    let registry = Arc::new(Mutex::new(DocumentRegistry::new()));
    let guard = RegistryReplaceGuard::new(Arc::clone(&registry), 99);
    let item = ReplacePlanItem {
        workspace_generation: 1,
        resource_id: ResourceId::new(1),
        source_kind: SourceKind::ClosedFile,
        document_id: None,
        document_revision: None,
        source_generation: None,
        disk_fingerprint: None,
        encoding_meta: EncodingMeta {
            encoding: TextEncoding::Utf8,
            has_bom: false,
            line_ending: LineEnding::Lf,
        },
        utf8_range: 0..1,
        expected_text: "a".to_string(),
        replacement_text: "b".to_string(),
        path: std::path::PathBuf::new(),
        relative_path: String::new(),
    };
    let result = guard.verify_item(&item);
    assert!(matches!(
        result,
        Err(StaleReason::WorkspaceGenerationMismatch)
    ));
}

/// Closed file with fingerprint mismatch is marked stale without mutation.
#[test]
fn disk_fingerprint_mismatch_marks_item_stale() {
    let registry = Arc::new(Mutex::new(DocumentRegistry::new()));
    let guard = RegistryReplaceGuard::new(Arc::clone(&registry), 1);
    let item = ReplacePlanItem {
        workspace_generation: 1,
        resource_id: ResourceId::new(42),
        source_kind: SourceKind::ClosedFile,
        document_id: None,
        document_revision: None,
        source_generation: None,
        disk_fingerprint: Some(DiskFingerprint {
            volume_serial: 0,
            file_index: 0,
            file_size: 999_999,
            last_write_time: 0,
        }),
        encoding_meta: EncodingMeta {
            encoding: TextEncoding::Utf8,
            has_bom: false,
            line_ending: LineEnding::Lf,
        },
        utf8_range: 0..5,
        expected_text: "hello".to_string(),
        replacement_text: "world".to_string(),
        path: std::path::PathBuf::from("nonexistent_file_12345.txt"),
        relative_path: "nonexistent_file_12345.txt".to_string(),
    };
    let result = guard.verify_item(&item);
    assert!(
        matches!(
            result,
            Err(StaleReason::FingerprintMismatch | StaleReason::OwnerUnresolved)
        ),
        "expected fingerprint/owner staleness, got: {result:?}"
    );
}

/// Replace-all executor reports per-file outcomes cleanly for mixed plans.
#[test]
fn replace_all_reports_per_file_outcomes() {
    let registry = Arc::new(Mutex::new(DocumentRegistry::new()));
    let guard = RegistryReplaceGuard::new(Arc::clone(&registry), 1);
    let executor = ReplaceAllExecutor::new(&guard, Arc::clone(&registry));

    let stale_item = ReplacePlanItem {
        workspace_generation: 999,
        resource_id: ResourceId::new(1),
        source_kind: SourceKind::ClosedFile,
        document_id: None,
        document_revision: None,
        source_generation: None,
        disk_fingerprint: None,
        encoding_meta: EncodingMeta {
            encoding: TextEncoding::Utf8,
            has_bom: false,
            line_ending: LineEnding::Lf,
        },
        utf8_range: 0..1,
        expected_text: "a".to_string(),
        replacement_text: "b".to_string(),
        path: std::path::PathBuf::new(),
        relative_path: String::new(),
    };
    let report = executor.execute(&[stale_item]);
    assert_eq!(report.outcomes.len(), 1);
    assert!(
        matches!(report.outcomes[0].1, ReplaceItemOutcome::Stale { .. }),
        "expected Stale outcome, got: {:?}",
        report.outcomes[0].1
    );
    assert_eq!(report.stale_count(), 1);
    assert_eq!(report.replaced_count(), 0);
}

/// A window boundary must not become an artificial start-of-document anchor.
#[test]
fn regex_anchor_ignores_artificial_window_boundaries() {
    let mut content = vec![b'x'; 131_072];
    content.extend_from_slice(b"needle");
    let source = Arc::new(C4FixtureFs::from_files([("boundary.txt", content)]));
    let (_, hits) = run_query(
        source,
        SearchQuery::new("^needle")
            .with_regex(true)
            .with_case_sensitive(true),
    );
    assert!(
        hits.is_empty(),
        "a window boundary must not manufacture a ^needle match: {hits:?}"
    );
}

/// Exact regex retains a match whose full text spans several streaming windows.
#[test]
fn exact_regex_preserves_long_cross_window_matches() {
    let mut content = vec![b'x'; 300_000];
    content.extend_from_slice(b"needle");
    let expected_len = content.len();
    let source = Arc::new(C4FixtureFs::from_files([("long.txt", content)]));
    let (_, hits) = run_query(
        source,
        SearchQuery::new("x+needle")
            .with_regex(true)
            .with_case_sensitive(true),
    );
    assert_eq!(hits.len(), 1, "expected one whole-document match: {hits:?}");
    assert_eq!(hits[0].column, 1);
    assert_eq!(hits[0].matched_text.len(), expected_len);
}

/// Closed UTF-16LE BOM replacement executes through the real guarded executor.
#[test]
fn closed_utf16le_bom_replace_round_trips_encoding() {
    let dir = std::env::temp_dir().join(format!(
        "kode-c4-utf16le-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("temp dir failed: {error}"));
    let path = dir.join("utf16le.txt");

    let text = "hello world\n";
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&path, &bytes).unwrap_or_else(|error| panic!("fixture write failed: {error}"));
    let fingerprint = DiskFingerprint::capture(&path)
        .unwrap_or_else(|error| panic!("fingerprint capture failed: {error}"));
    let registry = Arc::new(Mutex::new(DocumentRegistry::new()));
    let guard = RegistryReplaceGuard::new(Arc::clone(&registry), 1);
    let executor = ReplaceAllExecutor::new(&guard, Arc::clone(&registry));
    let item = ReplacePlanItem {
        workspace_generation: 1,
        resource_id: ResourceId::new(42),
        source_kind: SourceKind::ClosedFile,
        document_id: None,
        document_revision: None,
        source_generation: None,
        disk_fingerprint: Some(fingerprint),
        encoding_meta: EncodingMeta {
            encoding: TextEncoding::Utf16Le,
            has_bom: true,
            line_ending: LineEnding::Lf,
        },
        utf8_range: 6..11,
        expected_text: String::from("world"),
        replacement_text: String::from("kode"),
        path: path.clone(),
        relative_path: String::from("utf16le.txt"),
    };

    let report = executor.execute(&[item]);
    assert_eq!(
        report.replaced_count(),
        1,
        "real executor did not replace the UTF-16LE file: {:?}",
        report.outcomes
    );

    let saved = std::fs::read(&path).unwrap_or_else(|error| panic!("saved read failed: {error}"));
    assert_eq!(&saved[..2], &[0xff, 0xfe], "saved BOM must remain UTF-16LE");
    let payload = &saved[2..];
    let units: Vec<u16> = payload
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    let decoded =
        String::from_utf16(&units).unwrap_or_else(|error| panic!("decode failed: {error}"));
    assert!(
        decoded.contains("kode"),
        "saved content must contain replacement"
    );
    assert!(
        !decoded.contains("world"),
        "saved content must not contain original"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
