// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic admission, durability, degradation, and shutdown tests.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::DocumentRevision;

use super::{RECOVERY_QUEUE_BUDGET_BYTES, RecoveryQueueError, RecoveryTask, RecoveryWorker};

#[derive(Debug)]
struct TestTask {
    bytes: usize,
    revision: u64,
    output: Arc<Mutex<Vec<u64>>>,
    fail: Arc<AtomicBool>,
}

impl RecoveryTask for TestTask {
    fn reserved_bytes(&self) -> usize {
        self.bytes
    }

    fn run(&self) -> io::Result<()> {
        if self.fail.load(Ordering::Acquire) {
            return Err(io::Error::other("injected durable failure"));
        }
        match self.output.lock() {
            Ok(mut output) => output.push(self.revision),
            Err(_) => return Err(io::Error::other("test output poisoned")),
        }
        Ok(())
    }

    fn completed_revision(&self) -> Option<DocumentRevision> {
        Some(DocumentRevision::new(self.revision))
    }
}

fn task(bytes: usize, revision: u64, output: &Arc<Mutex<Vec<u64>>>) -> TestTask {
    TestTask {
        bytes,
        revision,
        output: Arc::clone(output),
        fail: Arc::new(AtomicBool::new(false)),
    }
}

#[test]
fn queue_budget_is_four_mib_and_overflow_is_typed() {
    assert_eq!(RECOVERY_QUEUE_BUDGET_BYTES, 4 * 1024 * 1024);
    let worker = RecoveryWorker::with_budget(8);
    let output = Arc::new(Mutex::new(Vec::new()));
    let error = worker.push(task(9, 1, &output));
    assert!(matches!(
        error,
        Err(RecoveryQueueError::QueueFull {
            requested: 9,
            budget: 8
        })
    ));
    assert_eq!(worker.status().queued_bytes(), 0);
    worker
        .shutdown(Duration::from_secs(1))
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn reservation_releases_capacity_when_a_candidate_fails() {
    let worker = RecoveryWorker::with_budget(8);
    let reservation = worker.reserve(8).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(worker.status().queued_bytes(), 8);
    assert!(matches!(
        worker.reserve(1),
        Err(RecoveryQueueError::QueueFull { .. })
    ));
    drop(reservation);
    assert_eq!(worker.status().queued_bytes(), 0);
    let reservation = worker.reserve(8).unwrap_or_else(|error| panic!("{error}"));
    drop(reservation);
    worker
        .shutdown(Duration::from_secs(1))
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn successful_tasks_release_bytes_and_advance_durable_revision() {
    let worker = RecoveryWorker::new();
    let output = Arc::new(Mutex::new(Vec::new()));
    worker
        .push(task(32, 1, &output))
        .unwrap_or_else(|error| panic!("{error}"));
    worker
        .push(task(32, 2, &output))
        .unwrap_or_else(|error| panic!("{error}"));
    worker
        .flush_timeout(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(worker.durable_revision().raw(), 2);
    assert_eq!(worker.status().queued_bytes(), 0);
    assert_eq!(
        *output.lock().unwrap_or_else(|error| panic!("{error}")),
        vec![1, 2]
    );
    worker
        .shutdown(Duration::from_secs(1))
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn failed_task_is_retained_until_explicit_retry() {
    let worker = RecoveryWorker::new();
    let output = Arc::new(Mutex::new(Vec::new()));
    let fail = Arc::new(AtomicBool::new(true));
    worker
        .push(TestTask {
            bytes: 64,
            revision: 7,
            output: Arc::clone(&output),
            fail: Arc::clone(&fail),
        })
        .unwrap_or_else(|error| panic!("{error}"));
    let deadline = Instant::now() + Duration::from_secs(2);
    while !worker.checkpoint_degraded() && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(worker.checkpoint_degraded());
    assert_eq!(worker.status().queued_bytes(), 64);
    assert!(matches!(
        worker.flush_timeout(Duration::from_millis(1)),
        Err(RecoveryQueueError::CheckpointDegraded)
    ));
    fail.store(false, Ordering::Release);
    worker.retry().unwrap_or_else(|error| panic!("{error}"));
    worker
        .flush_timeout(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(worker.durable_revision().raw(), 7);
    assert_eq!(worker.status().queued_bytes(), 0);
    worker
        .shutdown(Duration::from_secs(1))
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn shutdown_drains_accepted_work() {
    let worker = RecoveryWorker::new();
    let output = Arc::new(Mutex::new(Vec::new()));
    worker
        .push(task(16, 3, &output))
        .unwrap_or_else(|error| panic!("{error}"));
    worker
        .shutdown(Duration::from_secs(2))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(worker.durable_revision().raw(), 3);
    assert!(worker.status().is_finished());
}
