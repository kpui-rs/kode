// @author kongweiguang

//! Shared K3-07 fixture and reference helpers.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_buffer::{TextBuffer, search::SearchQuery as BufferSearchQuery};

use crate::search::{
    GlobalSearchEngine, SearchBatch, SearchHit, SearchMode, SearchQuery, SearchSubscription,
};
use crate::workspace::{DirtyBufferSnapshot, FsEntry, WorkspaceFs};

#[derive(Debug, Default)]
pub(super) struct FixtureFs {
    pub(super) dirs: Mutex<HashMap<String, Vec<FsEntry>>>,
    pub(super) files: Mutex<HashMap<String, Vec<u8>>>,
    pub(super) dirty: Mutex<HashMap<String, DirtyBufferSnapshot>>,
    unreadable: Mutex<Vec<String>>,
}

impl FixtureFs {
    /// Builds a single-directory fixture with caller-provided file bodies.
    pub(super) fn from_files(files: impl IntoIterator<Item = (&'static str, Vec<u8>)>) -> Self {
        let mut entries = Vec::new();
        let mut bodies = HashMap::new();
        for (path, bytes) in files {
            entries.push(FsEntry::new(path, false, bytes.len() as u64));
            bodies.insert(path.to_owned(), bytes);
        }
        let mut dirs = HashMap::new();
        dirs.insert(String::new(), entries);
        Self {
            dirs: Mutex::new(dirs),
            files: Mutex::new(bodies),
            dirty: Mutex::new(HashMap::new()),
            unreadable: Mutex::new(Vec::new()),
        }
    }

    /// Replaces one disk body with a permission failure.
    pub(super) fn mark_unreadable(&self, path: &str) {
        if let Ok(mut unreadable) = self.unreadable.lock() {
            unreadable.push(path.to_owned());
        }
    }
}

impl WorkspaceFs for FixtureFs {
    /// Returns one deterministic direct-child listing.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        self.dirs
            .lock()
            .map_err(|_| io::Error::other("directory fixture lock poisoned"))
            .map(|dirs| dirs.get(relative_dir).cloned().unwrap_or_default())
    }

    /// Returns one synthetic file or a not-found/permission error.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        if self
            .unreadable
            .lock()
            .map_err(|_| io::Error::other("error fixture lock poisoned"))?
            .iter()
            .any(|path| path == relative_path)
        {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "injected"));
        }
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

/// Collects batches until completion and preserves their cumulative metadata.
pub(super) fn collect_until_complete(subscription: &SearchSubscription) -> Vec<SearchBatch> {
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

/// Returns deterministic temporary storage and removes it when the test ends.
pub(super) struct TempWorkspace(PathBuf);

impl TempWorkspace {
    /// Creates a unique temporary workspace without external test dependencies.
    pub(super) fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let path = std::env::temp_dir().join(format!("kode-kh03-{label}-{nanos}-{sequence}"));
        fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("temporary workspace creation failed: {error}"));
        Self(path)
    }

    /// Returns the temporary root path.
    pub(super) fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempWorkspace {
    /// Removes all test files after each filesystem integration case.
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Computes the shared buffer kernel's exact locations for parity assertions.
pub(super) fn kernel_locations(query: &SearchQuery, text: &str) -> Vec<(u64, u64, String)> {
    let buffer =
        TextBuffer::new(text).unwrap_or_else(|error| panic!("buffer setup failed: {error}"));
    let kernel_query = match query.mode() {
        SearchMode::Literal => BufferSearchQuery::Literal {
            needle: query.pattern.clone(),
            case_sensitive: query.case_sensitive,
        },
        SearchMode::Regex => BufferSearchQuery::Regex {
            pattern: query.pattern.clone(),
            case_sensitive: query.case_sensitive,
        },
    };
    kernel_query
        .find_all(&buffer, buffer.revision(), &kode_buffer::CancelToken::new())
        .unwrap_or_else(|error| panic!("shared kernel rejected valid fixture query: {error:?}"))
        .into_iter()
        .map(|found| {
            let start = usize::try_from(found.start().0).unwrap_or(text.len());
            let end = usize::try_from(found.end().0).unwrap_or(text.len());
            let prefix = text.get(..start).unwrap_or("");
            let line = prefix.bytes().filter(|byte| *byte == b'\n').count() as u64 + 1;
            let column = prefix
                .rsplit('\n')
                .next()
                .map_or(1, |tail| tail.len() as u64 + 1);
            (line, column, text.get(start..end).unwrap_or("").to_owned())
        })
        .collect()
}

/// Runs one query to completion and returns its final metadata and ordered hits.
pub(super) fn run_query(
    source: Arc<impl WorkspaceFs>,
    query: SearchQuery,
) -> (SearchBatch, Vec<SearchHit>) {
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
