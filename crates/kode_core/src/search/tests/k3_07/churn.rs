// @author kongweiguang

//! Cancellation and rapid-generation lifecycle checks.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::search::{GlobalSearchEngine, SearchQuery};
use crate::workspace::{FsEntry, WorkspaceFile, WorkspaceFs};

#[derive(Debug)]
struct ReadGate {
    released: Mutex<bool>,
    changed: Condvar,
    entered: mpsc::Sender<()>,
    signaled: AtomicBool,
}

struct BlockingReader {
    gate: Arc<ReadGate>,
    completed_read: bool,
}

impl Read for BlockingReader {
    /// Blocks one bounded read until cancellation is observed after release.
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.completed_read || output.is_empty() {
            return Ok(0);
        }
        if !self.gate.signaled.swap(true, Ordering::AcqRel) {
            let _ = self.gate.entered.send(());
        }
        let mut released = self
            .gate
            .released
            .lock()
            .map_err(|_| io::Error::other("read gate poisoned"))?;
        while !*released {
            released = self
                .gate
                .changed
                .wait(released)
                .map_err(|_| io::Error::other("read gate poisoned"))?;
        }
        let bytes = b"hit";
        let count = output.len().min(bytes.len());
        output[..count].copy_from_slice(&bytes[..count]);
        self.completed_read = true;
        Ok(count)
    }
}

impl Seek for BlockingReader {
    /// Reports successful rewind because cancellation is expected before scanning resumes.
    fn seek(&mut self, _position: SeekFrom) -> io::Result<u64> {
        Ok(0)
    }
}

#[derive(Debug)]
struct BlockingFs {
    gate: Arc<ReadGate>,
}

impl WorkspaceFs for BlockingFs {
    /// Returns one file that blocks when its content is opened.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        if relative_dir.is_empty() {
            Ok(vec![FsEntry::new("slow.rs", false, 1)])
        } else {
            Ok(Vec::new())
        }
    }

    /// Returns a missing ignore file; search content uses the blocking stream method.
    fn read_file(&self, _relative_path: &str) -> io::Result<Vec<u8>> {
        Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
    }

    /// Supplies a reader whose blocked read makes synchronous joins observable.
    fn open_file_for_search(&self, _relative_path: &str) -> io::Result<Box<dyn WorkspaceFile>> {
        Ok(Box::new(BlockingReader {
            gate: Arc::clone(&self.gate),
            completed_read: false,
        }))
    }
}

/// Cancels a rapid generation queue without waiting for any blocked file reader.
#[test]
fn cancellation_restart_churn_is_nonblocking_and_stale_batches_are_never_published() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let gate = Arc::new(ReadGate {
        released: Mutex::new(false),
        changed: Condvar::new(),
        entered: entered_tx,
        signaled: AtomicBool::new(false),
    });
    let engine = GlobalSearchEngine::new(
        Arc::new(BlockingFs {
            gate: Arc::clone(&gate),
        }),
        4,
    );
    let first = engine
        .start_search(SearchQuery::new("hit"))
        .unwrap_or_else(|error| panic!("first query did not start: {error}"));
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("first worker did not enter file read: {error}"));
    let mut subscriptions = vec![first];
    for _ in 0..10 {
        let start = Instant::now();
        let subscription = engine
            .start_search(SearchQuery::new("hit"))
            .unwrap_or_else(|error| panic!("replacement query did not start: {error}"));
        assert!(start.elapsed() < Duration::from_millis(100));
        subscriptions.push(subscription);
    }
    let close_start = Instant::now();
    engine
        .close_panel()
        .unwrap_or_else(|error| panic!("close did not cancel: {error}"));
    assert!(close_start.elapsed() < Duration::from_millis(100));
    if let Ok(mut released) = gate.released.lock() {
        *released = true;
        gate.changed.notify_all();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while engine.active_workers() > 0 && Instant::now() < deadline {
        thread::yield_now();
    }
    assert_eq!(engine.active_workers(), 0);
    assert_eq!(engine.workers_started(), engine.workers_finished());
    for subscription in subscriptions {
        let mut published = 0_usize;
        while let Ok(Some(_)) = subscription.try_recv() {
            published = published.saturating_add(1);
        }
        assert_eq!(published, 0, "a stale generation batch was delivered");
    }
}
