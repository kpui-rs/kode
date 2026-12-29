// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for the bounded 4 MiB ConPTY output queue, backpressure, and exit watcher.

use super::*;
use std::sync::atomic::AtomicUsize;

#[test]
fn fifty_mib_burst_respects_4mib_backpressure_and_coalesces_wakes() {
    const TOTAL: usize = 50 * 1024 * 1024;
    let buffer = Arc::new(OutputBuffer::with_capacity(PENDING_MAX_BYTES));
    let wakes = Arc::new(AtomicUsize::new(0));
    let wake_counter = Arc::clone(&wakes);
    buffer.register_wake(Arc::new(move || {
        wake_counter.fetch_add(1, Ordering::AcqRel);
    }));

    let mut remaining = TOTAL;
    spawn_reader_thread(
        move |dst| {
            if remaining == 0 {
                return Ok(0);
            }
            let n = remaining.min(dst.len());
            dst[..n].fill(b'X');
            remaining -= n;
            Ok(n)
        },
        Arc::clone(&buffer),
    );

    // Give the reader thread time to fill to the 4 MiB backpressure cap.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while buffer.peak_queued_bytes() < PENDING_MAX_BYTES && std::time::Instant::now() < deadline {
        thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(buffer.peak_queued_bytes(), PENDING_MAX_BYTES);
    assert_eq!(
        wakes.load(Ordering::Acquire),
        1,
        "filling 4 MiB queue without consumer drain must fire only one coalesced wake"
    );

    let mut read_buf = vec![0_u8; READ_CHUNK_BYTES];
    let mut drained = 0_usize;
    while drained < TOTAL || !buffer.is_closed() {
        let n = buffer.drain_into(&mut read_buf).expect("drain burst");
        if n == 0 {
            if buffer.is_eof() {
                break;
            }
            thread::yield_now();
            continue;
        }
        assert!(read_buf[..n].iter().all(|&b| b == b'X'));
        drained += n;
    }
    assert_eq!(drained, TOTAL);
    assert!(buffer.peak_queued_bytes() <= PENDING_MAX_BYTES);
}

#[test]
fn abandon_unblocks_full_reader_and_exit_watcher_records_code() {
    let buffer = Arc::new(OutputBuffer::with_capacity(64 * 1024));
    let wakes = Arc::new(AtomicUsize::new(0));
    let wake_counter = Arc::clone(&wakes);
    buffer.register_wake(Arc::new(move || {
        wake_counter.fetch_add(1, Ordering::AcqRel);
    }));
    let chunks = Arc::new(AtomicUsize::new(0));
    let produced = Arc::clone(&chunks);
    spawn_reader_thread(
        move |dst| {
            if produced.fetch_add(1, Ordering::AcqRel) >= 4 {
                return Ok(0);
            }
            dst[..32 * 1024].fill(b'Z');
            Ok(32 * 1024)
        },
        Arc::clone(&buffer),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while buffer.peak_queued_bytes() < 64 * 1024 && std::time::Instant::now() < deadline {
        thread::sleep(std::time::Duration::from_millis(2));
    }
    buffer.abandon();
    while !buffer.is_closed() && std::time::Instant::now() < deadline {
        thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(buffer.is_closed());

    spawn_exit_watcher(|| Some(42), Arc::clone(&buffer));
    while !buffer.child_exited() && std::time::Instant::now() < deadline {
        thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(buffer.exit_code(), Some(42));
}
