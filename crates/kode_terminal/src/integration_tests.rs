// @author kongweiguang

//! End-to-end tests for streaming decode, parser security, grid ownership, and PTY pacing.

use crate::grid::TermGrid;
use crate::session::TerminalSession;
use crate::utf8_stream::{Utf8Output, Utf8StreamDecoder};
use crate::vt_parser::{VtParser, VtSink, sanitize_osc_link};
use crate::{TERM_ATTR_WIDE_LEAD, TERM_ATTR_WIDE_SPACER, TerminalRevision};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct RandomFragments<'a> {
    bytes: &'a [u8],
    sizes: &'a [u8],
    next: usize,
    offset: usize,
}

impl<'a> Iterator for RandomFragments<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        let count = usize::from(*self.sizes.get(self.next)?);
        self.next += 1;
        let start = self.offset;
        self.offset += count;
        self.bytes.get(start..self.offset)
    }
}

struct CoalescedFragments<'a> {
    bytes: &'a [u8],
    batch_ends: &'a [usize],
    next: usize,
    offset: usize,
}

impl<'a> Iterator for CoalescedFragments<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        let end = *self.batch_ends.get(self.next)?;
        self.next += 1;
        let start = self.offset;
        self.offset = end;
        self.bytes.get(start..end)
    }
}

#[derive(Debug)]
struct RandomChunkPlan {
    fragment_sizes: Vec<u8>,
    batch_ends: Vec<usize>,
    min_fragment: usize,
    max_fragment: usize,
}

impl RandomChunkPlan {
    fn new(total: usize) -> Self {
        let mut state = 0xA341_316C_u32;
        let mut remaining = total;
        let mut offset = 0;
        let mut batch_len = 0;
        let mut fragment_sizes = Vec::with_capacity(total / 4);
        let mut batch_ends = Vec::with_capacity(total / (16 * 1024));
        let mut min_fragment = usize::MAX;
        let mut max_fragment = 0;
        while remaining > 0 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let count = (state as usize % 7 + 1).min(remaining);
            fragment_sizes.push(count as u8);
            remaining -= count;
            offset += count;
            batch_len += count;
            min_fragment = min_fragment.min(count);
            max_fragment = max_fragment.max(count);
            if batch_len >= 16 * 1024 {
                batch_ends.push(offset);
                batch_len = 0;
            }
        }
        if batch_len > 0 {
            batch_ends.push(total);
        }
        Self {
            fragment_sizes,
            batch_ends,
            min_fragment,
            max_fragment,
        }
    }

    fn fragments<'a>(&'a self, bytes: &'a [u8]) -> RandomFragments<'a> {
        RandomFragments {
            bytes,
            sizes: &self.fragment_sizes,
            next: 0,
            offset: 0,
        }
    }

    fn coalesced<'a>(&'a self, bytes: &'a [u8]) -> CoalescedFragments<'a> {
        CoalescedFragments {
            bytes,
            batch_ends: &self.batch_ends,
            next: 0,
            offset: 0,
        }
    }
}

#[derive(Default)]
struct TextCollector(String);

impl Utf8Output for TextCollector {
    fn ascii_run(&mut self, bytes: &[u8]) {
        self.0.push_str(core::str::from_utf8(bytes).unwrap_or(""));
    }

    fn scalar(&mut self, value: char) {
        self.0.push(value);
    }
}

struct GridTarget<'a> {
    parser: &'a mut VtParser,
    grid: &'a mut TermGrid,
    replacements: &'a mut usize,
}

impl Utf8Output for GridTarget<'_> {
    fn ascii_run(&mut self, bytes: &[u8]) {
        self.parser.feed_ascii(bytes, self.grid);
    }

    fn scalar(&mut self, value: char) {
        if value == '\u{fffd}' {
            *self.replacements += 1;
        }
        self.parser.feed_char(value, self.grid);
    }
}

#[test]
fn utf8_decoder_handles_every_boundary_and_recovers_after_invalid_bytes() {
    for value in ["¢", "界", "😀"] {
        let bytes = value.as_bytes();
        for split in 1..bytes.len() {
            let mut decoder = Utf8StreamDecoder::new();
            let mut output = TextCollector::default();
            decoder.feed(&bytes[..split], &mut output);
            assert_eq!(decoder.pending_len(), split);
            decoder.feed(&bytes[split..], &mut output);
            decoder.finish(&mut output);
            assert_eq!(output.0, value);
        }
    }

    let mut decoder = Utf8StreamDecoder::new();
    let mut output = TextCollector::default();
    decoder.feed(&[0xE2, b'(', 0xA1, b'K', 0xF0, 0x9F], &mut output);
    decoder.finish(&mut output);
    assert_eq!(output.0, "\u{fffd}(\u{fffd}K\u{fffd}");
}

#[test]
fn osc_link_sanitizer_allows_only_web_and_safe_relative_targets() {
    assert_eq!(
        sanitize_osc_link("https://example.com/a"),
        Some("https://example.com/a".to_owned())
    );
    assert_eq!(
        sanitize_osc_link("http://localhost:8080"),
        Some("http://localhost:8080".to_owned())
    );
    assert_eq!(
        sanitize_osc_link("src\\./terminal.rs"),
        Some("src/terminal.rs".to_owned())
    );
    assert_eq!(
        sanitize_osc_link("https://exa\nmple.com"),
        Some("https://example.com".to_owned())
    );
    for rejected in [
        "javascript:alert(1)",
        "data:text/html,unsafe",
        "file://evil/share",
        "cmd:whoami",
        "powershell:Start-Process",
        "..\\secret.txt",
        "\\\\server\\share",
        "C:\\Windows\\system.ini",
    ] {
        assert!(
            sanitize_osc_link(rejected).is_none(),
            "accepted {rejected:?}"
        );
    }

    let mut parser = VtParser::new();
    let mut grid = TermGrid::new(20, 2);
    parser.feed_ascii(b"\x1b]8;;https://safe.example/file\x07", &mut grid);
    assert_eq!(grid.hyperlink_count(), 1);
    parser.feed_ascii(b"\x1b]8;;javascript:alert(1)\x07", &mut grid);
    assert_eq!(grid.hyperlink_count(), 0);
    parser.feed_ascii(b"\x1b]8;;https://safe.example/", &mut grid);
    parser.feed_ascii(&vec![b'x'; 8_000], &mut grid);
    assert_eq!(parser.buffered_osc_len(), 4096);
    parser.feed_ascii(b"\x07", &mut grid);
    assert_eq!(parser.buffered_osc_len(), 0);
    assert_eq!(grid.hyperlink_count(), 0);
}

#[test]
fn grid_preserves_wide_cells_reflows_and_retires_ring_metadata() {
    let mut grid = TermGrid::with_limits(4, 2, 2, 2, 2);
    grid.print_char('界');
    assert_ne!(
        grid.cell(0, 0)
            .map(|cell| cell.attr_flags & TERM_ATTR_WIDE_LEAD),
        Some(0)
    );
    assert_ne!(
        grid.cell(0, 1)
            .map(|cell| cell.attr_flags & TERM_ATTR_WIDE_SPACER),
        Some(0)
    );
    grid.print_char('e');
    grid.print_char('\u{301}');
    assert!(
        grid.cell(0, 2)
            .is_some_and(|cell| cell.scalar_or_cluster_id & 0x8000_0000 != 0)
    );

    let mut reflow = TermGrid::new(4, 2);
    reflow.print_ascii(b"abcdef");
    reflow.resize(3, 3);
    assert_eq!(reflow.cols(), 3);
    assert_eq!(reflow.rows(), 3);
    assert_eq!(
        reflow.cell(1, 0).map(|cell| cell.scalar_or_cluster_id),
        Some(u32::from(b'a'))
    );
    assert_eq!(
        reflow.cell(2, 2).map(|cell| cell.scalar_or_cluster_id),
        Some(u32::from(b'f'))
    );

    let mut ring = TermGrid::with_limits(4, 1, 2, 2, 2);
    for _ in 0..40 {
        ring.print_char('x');
        ring.print_char('\u{301}');
        ring.carriage_return();
        ring.line_feed();
    }
    assert_eq!(ring.scrollback_len(), 2);
    assert!(ring.grapheme_count() <= ring.grapheme_capacity());
    assert!(ring.grapheme_count() <= 2);
}

#[test]
fn grid_delta_packs_dirty_rows_and_marks_resize_and_alternate_transitions_full() {
    let mut grid = TermGrid::new(5, 2);
    let first = grid
        .take_delta(TerminalRevision::INITIAL)
        .expect("initial repaint");
    assert!(first.is_full_repaint());
    grid.print_ascii(b"row");
    let changed = grid
        .take_delta(first.target_revision())
        .expect("dirty delta");
    assert!(!changed.is_full_repaint());
    assert_eq!(changed.dirty_rows(), &[0]);
    assert_eq!(changed.dirty_row_cells(0).map(|cells| cells.len()), Some(5));

    grid.resize(7, 3);
    assert!(
        grid.take_delta(changed.target_revision())
            .is_some_and(|delta| delta.is_full_repaint())
    );
    grid.set_private_mode(1049, true);
    grid.print_ascii(b"ALT");
    assert!(grid.is_alternate_screen());
    let alternate = grid
        .take_delta(TerminalRevision::new(3))
        .expect("alternate repaint");
    assert!(alternate.is_full_repaint());
    grid.set_private_mode(1049, false);
    assert!(!grid.is_alternate_screen());
    assert_eq!(
        grid.cell(1, 0).map(|cell| cell.scalar_or_cluster_id),
        Some(u32::from(b'r'))
    );
}

#[test]
#[allow(
    clippy::print_stdout,
    reason = "The release throughput gate prints its measured duration."
)]
fn fifty_megabyte_mixed_stream_is_split_safely_and_keeps_tables_bounded() {
    let size = if cfg!(debug_assertions) {
        2 * 1024 * 1024
    } else {
        50 * 1024 * 1024
    };
    let stream = mixed_stream(size);
    let plan = RandomChunkPlan::new(stream.len());
    assert_eq!(plan.min_fragment, 1);
    assert_eq!(plan.max_fragment, 7);
    assert!(plan.fragment_sizes.len() >= stream.len() / 7);

    let (mut chunked, chunked_replacements, _) = feed_grid_fragments(plan.fragments(&stream));
    assert_grid_result(&mut chunked, chunked_replacements, cfg!(debug_assertions));

    let (mut batched, replacements, elapsed) = feed_grid_fragments(plan.coalesced(&stream));
    println!("50 MB mixed stream: {} ms", elapsed.as_millis());
    assert_grid_result(&mut batched, replacements, cfg!(debug_assertions));
    #[cfg(not(debug_assertions))]
    assert!(
        elapsed < Duration::from_millis(150),
        "50 MB stream took {elapsed:?}"
    );
}

fn feed_grid_fragments<'a, I>(fragments: I) -> (TermGrid, usize, Duration)
where
    I: IntoIterator<Item = &'a [u8]>,
{
    let mut decoder = Utf8StreamDecoder::new();
    let mut parser = VtParser::new();
    let mut grid = TermGrid::new(160, 24);
    let mut replacements = 0;
    let started = Instant::now();
    decoder.feed_fragments(
        fragments,
        &mut GridTarget {
            parser: &mut parser,
            grid: &mut grid,
            replacements: &mut replacements,
        },
    );
    decoder.finish(&mut GridTarget {
        parser: &mut parser,
        grid: &mut grid,
        replacements: &mut replacements,
    });
    (grid, replacements, started.elapsed())
}

fn assert_grid_result(grid: &mut TermGrid, replacements: usize, debug_build: bool) {
    assert_eq!(replacements, 0);
    assert!(!grid.is_alternate_screen());
    assert!(grid.scrollback_len() <= 10_000);
    if debug_build {
        assert!(grid.scrollback_len() > 0);
    } else {
        assert_eq!(grid.scrollback_len(), 10_000);
    }
    assert!(grid.grapheme_count() <= grid.grapheme_capacity());
    assert!(grid.cell(0, 0).is_some());
}

fn mixed_stream(size: usize) -> Vec<u8> {
    let mut stream = Vec::with_capacity(size);
    stream.extend_from_slice(b"PRIMARY_TAG\r\n\x1b[38;2;31;117;203m");
    while stream.len() + 1800 < size {
        let line_start = stream.len();
        stream.resize(line_start + 1700, b'a');
        stream.extend_from_slice("界😀e\u{301}".as_bytes());
        stream.extend_from_slice(b"\x1b[48;2;2;3;4mZ\x1b[0m\r\n");
        if stream.len() % (1024 * 1024) < 1800 {
            stream.extend_from_slice(b"\x1b[?1049hALT\x1b[?1049l");
        }
    }
    stream.extend_from_slice(b"\x1b[?1049hALT_ONLY\x1b[?1049l\r\nPRIMARY_RESTORED");
    stream.resize(size, b'a');
    stream
}

#[test]
fn session_coalesces_worker_publication_and_joins_cleanly() {
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_target = Arc::clone(&wake_count);
    let session = TerminalSession::new(
        40,
        8,
        Arc::new(move || {
            wake_target.fetch_add(1, Ordering::Relaxed);
        }),
    );
    let initial = session
        .wait_for_delta(Duration::from_secs(1))
        .expect("initial frame");
    assert!(initial.is_full_repaint());
    assert_eq!(initial.target_revision(), TerminalRevision::new(1));

    for index in 0..400 {
        let bytes = format!("write-{index:04}\r\n");
        loop {
            match session.feed_bytes(bytes.as_bytes()) {
                Ok(()) => break,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => thread_yield(),
                Err(error) => panic!("worker rejected a write: {error}"),
            }
        }
    }
    let next = session
        .wait_for_delta(Duration::from_secs(2))
        .expect("flood frame");
    assert!(next.target_revision() > initial.target_revision());
    assert!(session.notification_count() <= 8);
    assert!(wake_count.load(Ordering::Relaxed) <= 8);
    session.request_full_sync().expect("full sync request");
    let full = session
        .wait_for_delta(Duration::from_secs(1))
        .expect("full sync frame");
    assert!(full.is_full_repaint());
    assert!(full.target_revision() > next.target_revision());
    session.shutdown().expect("clean worker join");
    assert!(session.is_worker_joined());
}

#[cfg(windows)]
#[test]
fn conpty_smoke_spawns_echo_resizes_and_joins() {
    let session = match TerminalSession::spawn_conpty(
        "cmd.exe /c echo KODE_CONPTY_OK",
        80,
        24,
        Arc::new(|| {}),
    ) {
        Ok(session) => session,
        Err(error) if conpty_explicitly_unsupported(&error) => return,
        Err(error) => panic!("ConPTY creation failed unexpectedly: {error}"),
    };

    let deadline = Instant::now() + Duration::from_secs(8);
    let mut found = false;
    while Instant::now() < deadline {
        if let Some(delta) = session.wait_for_delta(Duration::from_millis(250)) {
            found |= delta_contains(&delta, "KODE_CONPTY_OK");
            if found {
                break;
            }
        }
    }
    assert!(found, "ConPTY output did not contain KODE_CONPTY_OK");
    session.resize(100, 30).expect("resize ConPTY");
    session.shutdown().expect("shutdown ConPTY");
    assert!(session.is_worker_joined());
}

#[cfg(windows)]
fn conpty_explicitly_unsupported(error: &std::io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(50 | 120 | -2_147_024_846 | -2_147_467_263)
    ) || error.kind() == std::io::ErrorKind::Unsupported
}

fn delta_contains(delta: &crate::GridDelta, expected: &str) -> bool {
    let mut text = String::new();
    for slot in 0..delta.dirty_rows().len() {
        if let Some(cells) = delta.dirty_row_cells(slot) {
            for cell in cells {
                if cell.attr_flags & TERM_ATTR_WIDE_SPACER == 0
                    && cell.scalar_or_cluster_id & 0x8000_0000 == 0
                {
                    text.push(char::from_u32(cell.scalar_or_cluster_id).unwrap_or('\u{fffd}'));
                }
            }
            text.push('\n');
        }
    }
    text.contains(expected)
}

fn thread_yield() {
    std::thread::yield_now();
}
