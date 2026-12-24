// @author kongweiguang

//! Deterministic search lifecycle, filtering, and bounded-channel tests.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

mod c4;
mod c4rw;
mod k3_07;

use crate::search::{GlobalSearchEngine, SearchBatch, SearchQuery};
use crate::workspace::{FsEntry, WorkspaceFs};

#[derive(Debug, Default)]
struct MemoryFs {
    dirs: Mutex<HashMap<String, Vec<FsEntry>>>,
    files: Mutex<HashMap<String, Vec<u8>>>,
}

impl MemoryFs {
    /// Creates a fixture containing ignored, binary, oversized, and nested-rule files.
    fn filtering_fixture() -> Self {
        let mut dirs = HashMap::new();
        let mut files = HashMap::new();
        dirs.insert(
            String::new(),
            vec![
                FsEntry::new(".gitignore", false, 22),
                FsEntry::new("main.rs", false, 20),
                FsEntry::new("ignored.txt", false, 20),
                FsEntry::new("binary.bin", false, 9),
                FsEntry::new("large.txt", false, 128),
                FsEntry::new("target", true, 0),
                FsEntry::new("src", true, 0),
                FsEntry::new(".git", true, 0),
            ],
        );
        dirs.insert(
            "src".to_owned(),
            vec![
                FsEntry::new(".gitignore", false, 8),
                FsEntry::new("keep.rs", false, 4),
                FsEntry::new("skip.rs", false, 4),
            ],
        );
        dirs.insert("target".to_owned(), vec![FsEntry::new("out.rs", false, 4)]);
        dirs.insert(".git".to_owned(), vec![FsEntry::new("config", false, 4)]);
        files.insert(".gitignore".to_owned(), b"ignored.txt\ntarget/\n".to_vec());
        files.insert("main.rs".to_owned(), b"Rust rust crust\n".to_vec());
        files.insert("ignored.txt".to_owned(), b"rust\n".to_vec());
        files.insert("binary.bin".to_owned(), b"rust\0rust".to_vec());
        files.insert("large.txt".to_owned(), vec![b'r'; 128]);
        files.insert("src/.gitignore".to_owned(), b"skip.rs\n".to_vec());
        files.insert("src/keep.rs".to_owned(), b"rust".to_vec());
        files.insert("src/skip.rs".to_owned(), b"rust".to_vec());
        files.insert("target/out.rs".to_owned(), b"rust".to_vec());
        files.insert(".git/config".to_owned(), b"rust".to_vec());
        Self {
            dirs: Mutex::new(dirs),
            files: Mutex::new(files),
        }
    }

    /// Creates enough matching files to fill the 64-batch receiver without draining it.
    fn backpressure_fixture(file_count: usize) -> Self {
        let mut dirs = HashMap::new();
        let mut files = HashMap::new();
        let entries = (0..file_count)
            .map(|index| FsEntry::new(format!("file_{index:04}.rs"), false, 512))
            .collect();
        dirs.insert(String::new(), entries);
        let body = b"hit\n".repeat(128);
        for index in 0..file_count {
            files.insert(format!("file_{index:04}.rs"), body.clone());
        }
        Self {
            dirs: Mutex::new(dirs),
            files: Mutex::new(files),
        }
    }
}

impl WorkspaceFs for MemoryFs {
    /// Returns direct children from the requested synthetic directory.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        let dirs = self
            .dirs
            .lock()
            .map_err(|_| io::Error::other("directory lock poisoned"))?;
        Ok(dirs.get(relative_dir).cloned().unwrap_or_default())
    }

    /// Returns the requested synthetic file contents.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        let files = self
            .files
            .lock()
            .map_err(|_| io::Error::other("file lock poisoned"))?;
        files
            .get(relative_path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing file"))
    }
}

/// Collects batches until completion, failing if the worker does not finish promptly.
fn collect_until_complete(subscription: &crate::search::SearchSubscription) -> Vec<SearchBatch> {
    let deadline = Instant::now() + Duration::from_secs(2);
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

/// Verifies nested ignore handling, case policy, whole-word boundaries, binary skipping, and size limits.
#[test]
fn global_search_respects_filters_and_literal_matching_options() {
    let engine = GlobalSearchEngine::new(Arc::new(MemoryFs::filtering_fixture()), 4);
    let subscription = engine
        .start_search(
            SearchQuery::new("rust")
                .with_whole_word(true)
                .with_limits(20, 64),
        )
        .unwrap_or_else(|error| panic!("search did not start: {error}"));
    let batches = collect_until_complete(&subscription);
    let hits: Vec<_> = batches.iter().flat_map(|batch| batch.hits.iter()).collect();
    assert_eq!(hits.len(), 3);
    assert_eq!(hits.iter().filter(|hit| hit.path == "main.rs").count(), 2);
    assert!(hits.iter().any(|hit| hit.path == "src/keep.rs"));
    assert!(!hits.iter().any(|hit| hit.path == "ignored.txt"));
    assert!(!hits.iter().any(|hit| hit.path == "src/skip.rs"));
    assert!(!hits.iter().any(|hit| hit.path == "binary.bin"));
    assert!(!hits.iter().any(|hit| hit.path == "large.txt"));
    assert!(!hits.iter().any(|hit| hit.path.starts_with("target/")));
    engine
        .close_panel()
        .unwrap_or_else(|error| panic!("search did not close: {error}"));

    let sensitive = engine
        .start_search(
            SearchQuery::new("Rust")
                .with_case_sensitive(true)
                .with_limits(20, 64),
        )
        .unwrap_or_else(|error| panic!("case-sensitive search did not start: {error}"));
    let batches = collect_until_complete(&sensitive);
    let hits: Vec<_> = batches.iter().flat_map(|batch| batch.hits.iter()).collect();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "main.rs");
    assert_eq!((hits[0].line, hits[0].column), (1, 1));
    engine
        .close_panel()
        .unwrap_or_else(|error| panic!("case-sensitive search did not close: {error}"));
}

/// Fills the bounded channel, cancels while sends are backpressured, then runs ten stale generations.
#[test]
fn cancellation_unblocks_full_channel_and_drops_stale_generations() {
    let engine = GlobalSearchEngine::new(Arc::new(MemoryFs::backpressure_fixture(300)), 4);
    let first = engine
        .start_search(SearchQuery::new("hit").with_limits(512, 1_024))
        .unwrap_or_else(|error| panic!("first search did not start: {error}"));
    let deadline = Instant::now() + Duration::from_secs(2);
    while engine.backpressure_events() == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(2));
    }
    assert!(
        engine.backpressure_events() > 0,
        "the bounded channel never filled"
    );
    let cancel_start = Instant::now();
    engine
        .close_panel()
        .unwrap_or_else(|error| panic!("backpressured search did not cancel: {error}"));
    assert!(cancel_start.elapsed() < Duration::from_secs(1));
    // Use the deterministic idle wait instead of polling active_workers(), which raced
    // with spawned threads that had not yet entered their worker guard.
    assert!(
        engine.wait_for_idle(Duration::from_secs(5)),
        "workers did not become idle after cancellation"
    );
    assert_eq!(engine.active_workers(), 0);
    assert_eq!(engine.workers_started(), engine.workers_finished());

    let mut subscriptions = Vec::new();
    for index in 0..10 {
        let pattern = match index % 3 {
            0 => "h",
            1 => "hi",
            _ => "hit",
        };
        let subscription = engine
            .start_search(SearchQuery::new(pattern).with_limits(512, 1_024))
            .unwrap_or_else(|error| panic!("rapid search {index} did not start: {error}"));
        subscriptions.push(subscription);
        thread::sleep(Duration::from_millis(2));
    }
    engine
        .close_panel()
        .unwrap_or_else(|error| panic!("rapid searches did not close: {error}"));
    let current_generation = engine.current_generation();
    for subscription in &subscriptions {
        while let Ok(Some(batch)) = subscription.try_recv() {
            assert!(batch.generation >= current_generation);
        }
    }
    assert!(subscriptions.iter().any(|item| item.stale_dropped() > 0));
    drop(first);
    assert!(
        engine.wait_for_idle(Duration::from_secs(5)),
        "workers did not become idle after rapid-generation shutdown"
    );
    assert_eq!(engine.active_workers(), 0);
    assert_eq!(engine.workers_started(), engine.workers_finished());
}
