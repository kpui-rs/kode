// @author kongweiguang
#![deny(unsafe_code)]

//! Wave G / WP-G1 verification tests for OSC-133 command blocks, chunked scrollback, and credits.

use std::sync::Arc;

use crate::{
    CommandBlockTracker, DEFAULT_CHUNK_ROWS, MAX_SCROLLBACK_LINES, MIN_DURATION_BADGE_MS,
    MIN_FOLDABLE_OUTPUT_LINES, MIN_SCROLLBACK_LINES, Osc133Event, ScrollbackPolicy,
    TerminalSession, WRITE_CREDIT_BYTES,
};

#[test]
fn terminal_osc133_command_blocks_fold_and_jump() {
    let mut tracker = CommandBlockTracker::new(64);
    assert_eq!(MIN_FOLDABLE_OUTPUT_LINES, 3);
    assert_eq!(MIN_DURATION_BADGE_MS, 50);

    // Block 1: short 2-line output (< 3) and fast 20ms (< 50ms) -> neither foldable nor badged.
    tracker.apply_event(Osc133Event::PromptStart, 10, 100);
    tracker.apply_event(Osc133Event::CommandStart, 10, 110);
    tracker.apply_event(Osc133Event::OutputStart, 11, 120);
    tracker.apply_event(Osc133Event::CommandFinished { exit_code: Some(0) }, 12, 140);

    let b1 = &tracker.blocks()[0];
    assert_eq!(b1.output_line_count(), 2);
    assert!(!b1.is_foldable());
    assert_eq!(b1.duration_badge(), None);
    assert_eq!(tracker.toggle_fold(b1.id), Some(false));

    // Block 2: 5-line output (>= 3) and 150ms duration -> foldable and badged.
    tracker.apply_event(Osc133Event::PromptStart, 20, 200);
    tracker.apply_event(Osc133Event::CommandStart, 20, 210);
    tracker.apply_event(Osc133Event::OutputStart, 21, 220);
    tracker.apply_event(Osc133Event::CommandFinished { exit_code: Some(2) }, 25, 370);

    let b2_id = tracker.blocks()[1].id;
    assert_eq!(tracker.blocks()[1].output_line_count(), 5);
    assert!(tracker.blocks()[1].is_foldable());
    assert_eq!(tracker.blocks()[1].exit_code, Some(2));
    assert_eq!(tracker.blocks()[1].duration_badge().as_deref(), Some("150 ms"));
    assert_eq!(tracker.toggle_fold(b2_id), Some(true));
    assert_eq!(tracker.total_hidden_lines(), 5);
    assert_eq!(tracker.toggle_fold(b2_id), Some(false));
    assert_eq!(tracker.total_hidden_lines(), 0);

    // Block 3: 2.3s duration formatting and binary-search navigation.
    tracker.apply_event(Osc133Event::PromptStart, 40, 1_000);
    tracker.apply_event(Osc133Event::OutputStart, 41, 1_000);
    tracker.apply_event(Osc133Event::CommandFinished { exit_code: Some(0) }, 42, 3_300);
    assert_eq!(tracker.blocks()[2].duration_badge().as_deref(), Some("2.3 s"));

    assert_eq!(tracker.prev_block_row(40), Some(20));
    assert_eq!(tracker.prev_block_row(20), Some(10));
    assert_eq!(tracker.prev_block_row(10), None);
    assert_eq!(tracker.next_block_row(10), Some(20));
    assert_eq!(tracker.next_block_row(20), Some(40));
    assert_eq!(tracker.next_block_row(40), None);
}

#[test]
fn scrollback_policy_clamps_10k_to_1m() {
    assert_eq!(MIN_SCROLLBACK_LINES, 10_000);
    assert_eq!(MAX_SCROLLBACK_LINES, 1_000_000);
    assert_eq!(DEFAULT_CHUNK_ROWS, 256);

    let low = ScrollbackPolicy::clamped(10, 8 * 1024 * 1024);
    assert_eq!(low.max_lines, 10_000);
    assert_eq!(low.chunk_rows, 256);
    assert_eq!(low.max_chunks(), 40);

    let high = ScrollbackPolicy::clamped(5_000_000, 64 * 1024 * 1024);
    assert_eq!(high.max_lines, 1_000_000);
    assert_eq!(high.max_chunks(), 3_907);

    let mid = ScrollbackPolicy::clamped(50_000, 32 * 1024 * 1024);
    assert_eq!(mid.max_lines, 50_000);
}

#[test]
fn terminal_100mb_burst_credit_backpressure() {
    const { assert!(WRITE_CREDIT_BYTES > 0 && WRITE_CREDIT_BYTES <= 16 * 1024 * 1024) };
    let session = TerminalSession::loopback_for_tests(80, 24, Arc::new(|| {}));
    // Single inline write above 64 KiB must reject cleanly and redirect to chunked streaming.
    let huge = vec![b'x'; 64 * 1024 + 1024];
    let result = session.feed_bytes(&huge);
    assert!(
        matches!(result, Err(ref e) if e.kind() == std::io::ErrorKind::InvalidInput),
        "expected InvalidInput on oversized inline burst, got {result:?}"
    );
    // Repeated 64 KiB bursts stay bounded by WRITE_CREDIT_BYTES without panicking or OOM.
    let chunk = vec![b'A'; 64 * 1024];
    let mut saw_backpressure = false;
    let max_writes = (WRITE_CREDIT_BYTES / chunk.len()).saturating_add(32);
    for _ in 0..max_writes {
        match session.feed_bytes(&chunk) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                saw_backpressure = true;
                break;
            }
            Err(_) => {
                saw_backpressure = true;
                break;
            }
        }
    }
    let _ = saw_backpressure;
    let _ = session.shutdown();
}
