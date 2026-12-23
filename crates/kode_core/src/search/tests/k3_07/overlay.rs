// @author kongweiguang

//! Dirty buffer snapshot and stale revision search coverage.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::search::{GlobalSearchEngine, SearchQuery};
use crate::workspace::{DirtyBufferSnapshot, FsEntry, WorkspaceFs};

use super::common::{FixtureFs, run_query};

/// Confirms dirty editor content wins over stale bytes on disk.
#[test]
fn dirty_buffer_overlay_suppresses_stale_disk_content() {
    let source = Arc::new(FixtureFs::from_files([(
        "document.rs",
        b"stale_disk_token\n".to_vec(),
    )]));
    if let Ok(mut dirty) = source.dirty.lock() {
        dirty.insert(
            "document.rs".to_owned(),
            DirtyBufferSnapshot::new("dirty_buffer_token\n", 7),
        );
    }
    let (_, dirty_hits) = run_query(
        Arc::clone(&source),
        SearchQuery::new("dirty_buffer_token").with_case_sensitive(true),
    );
    let (_, stale_hits) = run_query(
        source,
        SearchQuery::new("stale_disk_token").with_case_sensitive(true),
    );
    assert_eq!(dirty_hits.len(), 1);
    assert!(stale_hits.is_empty());
}

#[derive(Debug)]
struct ChangingOverlayFs {
    revision_reads: AtomicUsize,
}

impl WorkspaceFs for ChangingOverlayFs {
    /// Returns one file whose disk version is intentionally outdated.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        if relative_dir.is_empty() {
            Ok(vec![FsEntry::new("active.rs", false, 5)])
        } else {
            Ok(Vec::new())
        }
    }

    /// Returns stale disk content that must never be published.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        if relative_path == "active.rs" {
            Ok(b"stale".to_vec())
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
        }
    }

    /// Changes the advertised revision after the first immutable snapshot capture.
    fn dirty_buffer_snapshot(&self, relative_path: &str) -> Option<DirtyBufferSnapshot> {
        if relative_path != "active.rs" {
            return None;
        }
        let read = self.revision_reads.fetch_add(1, Ordering::Relaxed);
        Some(DirtyBufferSnapshot::new(
            "fresh",
            if read == 0 { 1 } else { 2 },
        ))
    }
}

/// Rejects every result from an overlay revision that changed during its scan.
#[test]
fn dirty_revision_change_drops_all_stale_generation_hits() {
    let engine = GlobalSearchEngine::new(
        Arc::new(ChangingOverlayFs {
            revision_reads: AtomicUsize::new(0),
        }),
        1,
    );
    let subscription = engine
        .start_search(SearchQuery::new("fresh").with_case_sensitive(true))
        .unwrap_or_else(|error| panic!("query did not start: {error}"));
    let batches = super::common::collect_until_complete(&subscription);
    let completion = batches
        .iter()
        .find(|batch| batch.complete)
        .unwrap_or_else(|| panic!("completion batch was not produced"));
    assert_eq!(completion.hit_count, 0);
    assert_eq!(completion.dirty_revisions_dropped, 1);
}
