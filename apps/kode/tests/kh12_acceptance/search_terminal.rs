// @author kongweiguang
#![deny(unsafe_code)]

//! Ignore-aware streaming search, UTF-8/VT fragmentation, and terminal write-credit checks.

use std::collections::HashMap;
use std::io;
use std::mem::size_of;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kode_core::search::{
    GlobalSearchEngine, MAX_RETAINED_SEARCH_BYTES, SearchBatch, SearchHit, SearchQuery,
    SearchTruncationReason,
};
use kode_core::workspace::{DirtyBufferSnapshot, FsEntry, StdWorkspaceFs, WorkspaceFs};
use kode_terminal::session::CancellationToken;
use kode_terminal::utf8_stream::{Utf8Output, Utf8StreamDecoder};
use kode_terminal::vt_parser::VtParser;
use kode_terminal::{TermGrid, WRITE_CREDIT_BYTES};

use super::{Metric, TempDir, must};

const SEARCH_WAIT: Duration = Duration::from_secs(10);

/// Runs D7 and D9 over real filesystem and terminal-session entry points.
pub(super) fn run() -> Vec<Metric> {
    let mut metrics = d7_streaming_search_with_ignore_overlay();
    metrics.extend(d9_fragmented_terminal_and_credit());
    metrics
}

#[derive(Debug)]
struct DiskOverlayFs {
    disk: StdWorkspaceFs,
    dirty: HashMap<String, DirtyBufferSnapshot>,
}

impl WorkspaceFs for DiskOverlayFs {
    /// Delegates directory access to the real temporary workspace.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        self.disk.read_dir(relative_dir)
    }

    /// Delegates file reads while leaving dirty paths to the immutable overlay.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        self.disk.read_file(relative_path)
    }

    /// Exposes the real root so search uses the production ignore-aware streaming walker.
    fn workspace_root(&self) -> Option<&Path> {
        Some(self.disk.root())
    }

    /// Replaces one disk file with a revision-bound editor snapshot during scan.
    fn dirty_buffer_snapshot(&self, relative_path: &str) -> Option<DirtyBufferSnapshot> {
        self.dirty.get(relative_path).cloned()
    }
}

/// Checks nested ignore negation, dirty content precedence, and global retention limits.
fn d7_streaming_search_with_ignore_overlay() -> Vec<Metric> {
    let temporary = TempDir::new("d7");
    write_file(temporary.path(), ".gitignore", b"ignored.log\n!keep.log\n");
    write_file(temporary.path(), "ignored.log", b"needle ignored\n");
    write_file(temporary.path(), "keep.log", b"needle allowed\n");
    write_file(temporary.path(), "dirty.rs", b"needle stale disk\n");
    write_file(temporary.path(), "nested/.gitignore", b"*.tmp\n!keep.tmp\n");
    write_file(
        temporary.path(),
        "nested/ignored.tmp",
        b"needle ignored nested\n",
    );
    write_file(
        temporary.path(),
        "nested/keep.tmp",
        b"needle allowed nested\n",
    );
    let source_bytes = [
        b"ignored.log\n!keep.log\n".len(),
        b"needle ignored\n".len(),
        b"needle allowed\n".len(),
        b"needle stale disk\n".len(),
        b"*.tmp\n!keep.tmp\n".len(),
        b"needle ignored nested\n".len(),
        b"needle allowed nested\n".len(),
    ]
    .into_iter()
    .sum::<usize>() as u64;
    let mut dirty = HashMap::new();
    dirty.insert(
        "dirty.rs".to_owned(),
        DirtyBufferSnapshot::new("needle from dirty overlay\n", 7),
    );
    let source = Arc::new(DiskOverlayFs {
        disk: StdWorkspaceFs::new(temporary.path()),
        dirty,
    });

    vec![
        d7_dirty_overlay_search_metric(&source, source_bytes),
        d7_hit_limit_metric(),
        d7_byte_limit_metric(),
    ]
}

/// Measures ignore-aware search while asserting dirty overlay and default retention behavior.
fn d7_dirty_overlay_search_metric(source: &Arc<DiskOverlayFs>, source_bytes: u64) -> Metric {
    let search_started = Instant::now();
    let engine = GlobalSearchEngine::new(Arc::clone(source), 1);
    let batches = collect_search(
        &engine,
        SearchQuery::new("needle").with_case_sensitive(true),
    );
    let completion = completed_batch(&batches);
    let paths = batches
        .iter()
        .flat_map(|batch| batch.hits.iter().map(|hit| hit.path.as_str()))
        .collect::<Vec<_>>();
    assert!(paths.contains(&"keep.log"));
    assert!(paths.contains(&"nested/keep.tmp"));
    assert!(paths.contains(&"dirty.rs"));
    assert!(!paths.contains(&"ignored.log"));
    assert!(!paths.contains(&"nested/ignored.tmp"));
    assert_eq!(completion.dirty_revisions_dropped, 0);
    assert!(completion.hit_count <= 100_000);
    assert!(completion.retained_bytes <= MAX_RETAINED_SEARCH_BYTES);

    Metric::new(
        "D7 streaming nested ignore and dirty overlay",
        "retained_search_payload_bytes",
        search_started,
        source_bytes,
        completion.retained_bytes as u64,
        completion.hit_count as u64,
    )
}

/// Measures the configured hit-count cap and checks its truncation reason.
fn d7_hit_limit_metric() -> Metric {
    let cap_started = Instant::now();
    let cap_fs = Arc::new(CappedSearchFs::new());
    let cap_engine =
        GlobalSearchEngine::with_retention_budget(cap_fs, 1, 2, MAX_RETAINED_SEARCH_BYTES);
    let capped_batches = collect_search(
        &cap_engine,
        SearchQuery::new("needle").with_case_sensitive(true),
    );
    let capped = completed_batch(&capped_batches);
    assert_eq!(capped.hit_count, 2);
    assert!(capped.truncated);
    assert_eq!(
        capped.truncation_reason,
        Some(SearchTruncationReason::HitLimit)
    );

    Metric::new(
        "D7 search hit cap",
        "retained_search_payload_bytes_at_hit_cap",
        cap_started,
        b"needle needle needle\n".len() as u64,
        capped.retained_bytes as u64,
        capped.hit_count as u64,
    )
}

/// Measures the configured byte cap and checks its truncation reason.
fn d7_byte_limit_metric() -> Metric {
    let byte_started = Instant::now();
    let byte_budget = size_of::<SearchHit>() + "many.rs".len() + "needle".len();
    let byte_engine = GlobalSearchEngine::with_retention_budget(
        Arc::new(CappedSearchFs::new()),
        1,
        100,
        byte_budget,
    );
    let byte_batches = collect_search(
        &byte_engine,
        SearchQuery::new("needle").with_case_sensitive(true),
    );
    let byte_capped = completed_batch(&byte_batches);
    assert_eq!(byte_capped.hit_count, 1);
    assert_eq!(byte_capped.retained_bytes, byte_budget);
    assert_eq!(
        byte_capped.truncation_reason,
        Some(SearchTruncationReason::ByteLimit)
    );

    Metric::new(
        "D7 search byte cap",
        "retained_search_payload_bytes_at_byte_cap",
        byte_started,
        b"needle needle needle\n".len() as u64,
        byte_capped.retained_bytes as u64,
        byte_capped.hit_count as u64,
    )
}

/// Provides three matches to the cap check without needing a synthetic search framework.
#[derive(Debug)]
struct CappedSearchFs {
    entries: Vec<FsEntry>,
}

impl CappedSearchFs {
    /// Creates one deterministic file with more hits than the configured retention budget.
    fn new() -> Self {
        Self {
            entries: vec![FsEntry::new("many.rs", false, 21)],
        }
    }
}

impl WorkspaceFs for CappedSearchFs {
    /// Returns the one fixture file only at the workspace root.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        Ok(if relative_dir.is_empty() {
            self.entries.clone()
        } else {
            Vec::new()
        })
    }

    /// Returns three literal matches for the hit-budget assertion.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        if relative_path == "many.rs" {
            Ok(b"needle needle needle\n".to_vec())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "missing cap fixture",
            ))
        }
    }
}

/// Writes one named fixture and creates its parent directory when necessary.
fn write_file(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        must(
            std::fs::create_dir_all(parent),
            "create search fixture directory",
        );
    }
    must(std::fs::write(path, bytes), "write search fixture");
}

/// Receives the engine's bounded batches until its explicit completion record arrives.
fn collect_search(engine: &GlobalSearchEngine, query: SearchQuery) -> Vec<SearchBatch> {
    let subscription = must(engine.start_search(query), "start streamed search");
    let deadline = Instant::now() + SEARCH_WAIT;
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
            Err(error) => panic!("search disconnected before completion: {error}"),
        }
    }
    panic!("search did not complete before its bounded test deadline")
}

/// Finds the mandatory final batch and fails if a worker ended without publishing completion.
fn completed_batch(batches: &[SearchBatch]) -> &SearchBatch {
    batches
        .iter()
        .find(|batch| batch.complete)
        .unwrap_or_else(|| panic!("search completion batch was missing"))
}

#[derive(Debug)]
struct GridDecoderTarget {
    parser: VtParser,
    grid: TermGrid,
    replacements: usize,
}

impl Utf8Output for GridDecoderTarget {
    /// Sends ASCII control and printable runs through the incremental VT parser.
    fn ascii_run(&mut self, bytes: &[u8]) {
        self.parser.feed_ascii(bytes, &mut self.grid);
    }

    /// Sends one decoded scalar through the parser and tracks replacement output.
    fn scalar(&mut self, value: char) {
        self.replacements += usize::from(value == '\u{fffd}');
        self.parser.feed_char(value, &mut self.grid);
    }
}

/// Exercises 1–7 byte UTF-8 fragments and a paste larger than the 256 KiB credit window.
fn d9_fragmented_terminal_and_credit() -> Vec<Metric> {
    let stream_started = Instant::now();
    let text = "\u{1b}[31ma中e\u{301}👩\u{200d}💻\tZ\u{1b}[0m".repeat(300);
    let bytes = text.as_bytes();
    let mut target = GridDecoderTarget {
        parser: VtParser::new(),
        grid: TermGrid::new(80, 24),
        replacements: 0,
    };
    let mut decoder = Utf8StreamDecoder::new();
    let mut state = 0x9e37_79b9_u32;
    let mut offset = 0;
    let mut fragments = 0_u64;
    while offset < bytes.len() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let count = ((state as usize % 7) + 1).min(bytes.len() - offset);
        decoder.feed(&bytes[offset..offset + count], &mut target);
        offset += count;
        fragments += 1;
    }
    decoder.finish(&mut target);
    assert_eq!(target.replacements, 0);
    assert!(target.grid.grapheme_count() > 0);
    assert_eq!(decoder.pending_len(), 0);
    let stream_metric = Metric::new(
        "D9 fragmented VT and UTF-8 stream",
        "streamed_input_bytes_without_replacement",
        stream_started,
        bytes.len() as u64,
        bytes.len() as u64,
        fragments,
    );

    let credit_started = Instant::now();
    let session = kode_terminal::TerminalSession::loopback_for_tests(80, 24, Arc::new(|| {}));
    let too_large = vec![b'x'; 64 * 1024 + 1];
    assert_eq!(
        session.feed_bytes(&too_large).map_err(|error| error.kind()),
        Err(io::ErrorKind::InvalidInput)
    );
    let paste = vec![b'p'; WRITE_CREDIT_BYTES * 2 + 8_123];
    let report = session.write_paste_chunked(&paste, &CancellationToken::new());
    assert_eq!(report.queued_bytes, paste.len());
    assert_eq!(report.acked_bytes, paste.len());
    assert_eq!(report.cancelled_bytes, 0);
    assert_eq!(report.failed_bytes, 0);
    must(session.shutdown(), "stop loopback terminal");
    let credit_metric = Metric::new(
        "D9 256 KiB terminal credit backpressure",
        "acked_paste_bytes",
        credit_started,
        paste.len() as u64,
        report.acked_bytes as u64,
        1,
    );
    vec![stream_metric, credit_metric]
}
