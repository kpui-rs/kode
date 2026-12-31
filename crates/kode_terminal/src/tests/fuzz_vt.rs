// @author kongweiguang

//! Deterministic property fuzz tests for streaming UTF-8 decoding, VT parsing, and `TermGrid`.
//!
//! Splits mixed CJK/emoji/OSC/CSI/SGR/scrollback streams at every 1..=4 byte boundary and asserts
//! zero panics and exact parity with single-shot decoding.

use crate::grid::TermGrid;
use crate::utf8_stream::{Utf8Output, Utf8StreamDecoder};
use crate::vt_parser::VtParser;
use crate::TerminalRevision;

const DEFAULT_SEED: u64 = 0x4B4F_4445_5654_465A;
const DEFAULT_FUZZ_ITERS: usize = 200;

const TOKENS: &[&[u8]] = &[
    b"hello ",
    "中文测试".as_bytes(),
    "🦀🚀".as_bytes(),
    "👨\u{200d}👩\u{200d}👧\u{200d}👦".as_bytes(),
    b"\r\n",
    b"\n",
    b"\x1b[31;1mred\x1b[0m",
    b"\x1b[38;2;10;200;255mrgb\x1b[m",
    b"\x1b[2J\x1b[1;1H",
    b"\x1b[?2004h",
    b"\x1b[?2004l",
    b"\x1b]0;title-\xe4\xb8\xad\x07",
    b"\x1b]8;;https://example.com\x07link\x1b]8;;\x07",
    b"\x1b]133;A\x07",
    b"\x1b]133;D;0\x07",
    b"\x1b[5S\x1b[2T",
    b"\x1b[999;999H",
    b"\x1b[10@abc\x1b[2P",
];

struct XorShift64(u64);

impl XorShift64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, upper_exclusive: usize) -> usize {
        if upper_exclusive == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper_exclusive
        }
    }
}

fn fuzz_iters() -> usize {
    std::env::var("KODE_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_FUZZ_ITERS)
}

struct GridFeed<'a> {
    parser: &'a mut VtParser,
    grid: &'a mut TermGrid,
}

impl Utf8Output for GridFeed<'_> {
    fn ascii_run(&mut self, bytes: &[u8]) {
        self.parser.feed_ascii(bytes, self.grid);
    }

    fn scalar(&mut self, value: char) {
        self.parser.feed_char(value, self.grid);
    }
}

fn run_stream(stream: &[u8], chunk_size: usize) -> (TermGrid, String) {
    let mut decoder = Utf8StreamDecoder::new();
    let mut parser = VtParser::new();
    let mut grid = TermGrid::new(40, 12);
    let mut sink = GridFeed {
        parser: &mut parser,
        grid: &mut grid,
    };
    if chunk_size == 0 {
        decoder.feed(stream, &mut sink);
    } else {
        for chunk in stream.chunks(chunk_size) {
            decoder.feed(chunk, &mut sink);
        }
    }
    decoder.finish(&mut sink);
    let title = grid.title().to_owned();
    let _delta = grid.take_delta(TerminalRevision::INITIAL);
    (grid, title)
}

fn build_stream(rng: &mut XorShift64) -> Vec<u8> {
    let count = 4 + rng.next_usize(24);
    let mut out = Vec::new();
    for _ in 0..count {
        out.extend_from_slice(TOKENS[rng.next_usize(TOKENS.len())]);
    }
    out
}

#[test]
fn fuzz_vt_chunk_boundaries_match_single_shot() {
    let iters = fuzz_iters();
    let mut rng = XorShift64::new(DEFAULT_SEED);

    for iter in 0..iters {
        let stream = build_stream(&mut rng);
        let (mut expected_grid, expected_title) = run_stream(&stream, 0);
        for chunk_size in 1..=4 {
            let (mut actual_grid, actual_title) = run_stream(&stream, chunk_size);
            assert_eq!(
                actual_title, expected_title,
                "iter {iter} chunk {chunk_size}: title diverged"
            );
            for row in 0..12 {
                assert_eq!(
                    actual_grid.row(row),
                    expected_grid.row(row),
                    "iter {iter} chunk {chunk_size}: row {row} diverged"
                );
            }
        }
    }
}

#[test]
fn fuzz_vt_arbitrary_invalid_utf8_and_escape_bursts_never_panic() {
    let iters = fuzz_iters();
    let mut rng = XorShift64::new(DEFAULT_SEED ^ 0x55AA_33CC);

    for _ in 0..iters {
        let len = 1 + rng.next_usize(128);
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            let pick = rng.next_usize(16);
            let b = match pick {
                0 => 0x1b,
                1 => b'[',
                2 => b']',
                3 => 0x07,
                4 => b';',
                5 => b'?',
                6 => 0xF0,
                7 => 0xE4,
                8 => 0x80,
                9 => 0xFF,
                _ => (rng.next_u64() & 0xFF) as u8,
            };
            bytes.push(b);
        }
        for chunk_size in 0..=4 {
            let _ = run_stream(&bytes, chunk_size);
        }
    }
}
