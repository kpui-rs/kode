// @author kongweiguang
#![deny(unsafe_code)]

//! Parallel search tests covering 5,000-file fan-out, exact hit parity, and streaming completion.

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::search::{GlobalSearchEngine, SearchQuery};
use crate::workspace::{FsEntry, WorkspaceFs};

#[derive(Debug)]
struct MemoryWorkspace {
    files: BTreeMap<String, String>,
}

impl WorkspaceFs for MemoryWorkspace {
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        if !relative_dir.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .files
            .iter()
            .map(|(path, body)| FsEntry::new(path.clone(), false, body.len() as u64))
            .collect())
    }

    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        self.files
            .get(relative_path)
            .map(|s| s.as_bytes().to_vec())
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }
}

#[test]
fn parallel_search_scans_5000_files_accurately_and_streams_batches() {
    let mut files = BTreeMap::new();
    let expected_hits = 50usize;
    for idx in 0..5_000usize {
        let body = if idx % 100 == 0 {
            format!("pub fn target_needle_{idx}() {{ let v = NEEDLE_TOKEN; }}\n")
        } else {
            format!("pub fn filler_{idx}() {{ let x = {idx}; }}\n")
        };
        files.insert(format!("file_{idx:04}.rs"), body);
    }
    let source = Arc::new(MemoryWorkspace { files });
    let engine = GlobalSearchEngine::new(source, 4);
    let query = SearchQuery::new("NEEDLE_TOKEN");

    let started = Instant::now();
    let sub = engine
        .start_search(query)
        .unwrap_or_else(|e| panic!("start_search failed: {e}"));
    let mut total_hits = 0usize;
    let mut complete = false;
    while let Ok(Some(batch)) = sub.recv_timeout(Duration::from_secs(10)) {
        total_hits += batch.hits.len();
        if batch.complete {
            complete = true;
            assert_eq!(batch.files_scanned, 5_000);
            break;
        }
    }
    assert!(complete, "parallel search must emit completion batch");
    assert_eq!(total_hits, expected_hits);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "5,000-file memory search took too long: {:?}",
        started.elapsed()
    );
}
