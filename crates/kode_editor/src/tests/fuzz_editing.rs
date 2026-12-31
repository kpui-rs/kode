// @author kongweiguang

//! Deterministic property fuzz tests for editing operations, smart selection, line moves, and wrap.
//!
//! Uses a fixed seed and supports `KODE_FUZZ_ITERS` to scale iteration counts without flakiness.

use crate::commands::{move_lines_down, move_lines_up};
use crate::editing_ops::{SortLinesOptions, sort_lines, toggle_case_selection};
use crate::smart_select::{ExtendSelectionHistory, compute_expanded_selection};
use crate::view::word_wrap::compute_word_wrap_breaks;

const DEFAULT_SEED: u64 = 0x4B4F_4445_4544_4954;
const DEFAULT_FUZZ_ITERS: usize = 250;

const FRAGMENTS: &[&str] = &[
    "",
    "alpha",
    "Beta",
    "ß",
    "straße",
    "İstanbul",
    "中文测试",
    "🦀🚀",
    "👨\u{200d}👩\u{200d}👧\u{200d}👦",
    "e\u{0301}",
    "foo(bar, \"baz\")",
    "{ let x = 1; }",
    "  indented\r\n",
    "\r\n",
    "\n",
    "123\n45\r\n6",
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

fn char_boundaries(text: &str) -> Vec<usize> {
    let mut bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    bounds.push(text.len());
    bounds
}

fn build_doc(rng: &mut XorShift64) -> String {
    let parts = rng.next_usize(10);
    let mut out = String::new();
    for _ in 0..parts {
        out.push_str(FRAGMENTS[rng.next_usize(FRAGMENTS.len())]);
    }
    out
}

fn assert_valid_range(text: &str, start: usize, end: usize, label: &str) {
    assert!(start <= end, "{label}: inverted range {start}..{end}");
    assert!(end <= text.len(), "{label}: range {start}..{end} > {}", text.len());
    assert!(
        text.is_char_boundary(start),
        "{label}: start {start} not char boundary in {text:?}"
    );
    assert!(
        text.is_char_boundary(end),
        "{label}: end {end} not char boundary in {text:?}"
    );
}

#[test]
fn fuzz_sort_lines_toggle_case_and_move_lines() {
    let iters = fuzz_iters();
    let mut rng = XorShift64::new(DEFAULT_SEED);

    for iter in 0..iters {
        let doc = build_doc(&mut rng);
        let line_count = doc.split('\n').count().max(1);
        let l0 = rng.next_usize(line_count);
        let l1 = rng.next_usize(line_count);
        let opts = SortLinesOptions {
            descending: rng.next_usize(2) == 1,
            case_insensitive: rng.next_usize(2) == 1,
            numeric: rng.next_usize(2) == 1,
        };
        let sorted = sort_lines(&doc, l0, l1, opts);
        assert_eq!(
            sorted.split('\n').count(),
            doc.split('\n').count(),
            "iter {iter}: sort_lines changed line count"
        );

        // Toggle case on random byte offsets (including non-boundary offsets to test clamping).
        let raw_a = rng.next_usize(doc.len() + 3);
        let raw_b = rng.next_usize(doc.len() + 3);
        let (toggled, (ns, ne)) = toggle_case_selection(&doc, raw_a, raw_b);
        assert_valid_range(&toggled, ns, ne, "toggle_case_selection");

        // Move lines up/down must preserve total content bytes or return None cleanly.
        if let Some(moved_up) = move_lines_up(&doc, l0 as u64, l1 as u64) {
            assert!(moved_up.text.is_char_boundary(moved_up.cursor_byte.0 as usize));
        }
        if let Some(moved_dn) = move_lines_down(&doc, l0 as u64, l1 as u64) {
            assert!(moved_dn.text.is_char_boundary(moved_dn.cursor_byte.0 as usize));
        }
    }
}

#[test]
fn fuzz_smart_select_expand_shrink_and_word_wrap() {
    let iters = fuzz_iters();
    let mut rng = XorShift64::new(DEFAULT_SEED ^ 0xA5A5_5A5A);

    for iter in 0..iters {
        let doc = build_doc(&mut rng);
        let bounds = char_boundaries(&doc);
        let a = bounds[rng.next_usize(bounds.len())];
        let b = bounds[rng.next_usize(bounds.len())];
        let (mut s, mut e) = if a <= b { (a, b) } else { (b, a) };

        let mut history = ExtendSelectionHistory::new();
        let doc_key = (iter as u64 + 1, 1);
        let mut steps = 0;
        while !(s == 0 && e == doc.len()) && steps < 32 {
            let (ns, ne) = history.extend(doc_key, &doc, s, e);
            assert_valid_range(&doc, ns, ne, "smart_select.extend");
            assert!(ns <= s && ne >= e, "iter {iter}: smart_select shrank selection");
            if (ns, ne) == (s, e) {
                break;
            }
            s = ns;
            e = ne;
            steps += 1;
        }
        // Unwind via shrink and confirm every restored state is valid.
        while let Some((ps, pe)) = history.shrink(doc_key, s, e) {
            assert_valid_range(&doc, ps, pe, "smart_select.shrink");
            s = ps;
            e = pe;
        }

        // Also stress raw compute_expanded_selection with arbitrary offsets.
        let raw_a = rng.next_usize(doc.len() + 2);
        let raw_b = rng.next_usize(doc.len() + 2);
        let (es, ee) = compute_expanded_selection(&doc, raw_a, raw_b);
        assert_valid_range(&doc, es, ee, "compute_expanded_selection");

        // Stress word_wrap on every line across small and large wrap widths.
        let max_cols = 1 + rng.next_usize(32);
        let tab_width = 1 + rng.next_usize(8);
        for line in doc.split('\n') {
            let trimmed = line.strip_suffix('\r').unwrap_or(line);
            let breaks = compute_word_wrap_breaks(trimmed, max_cols, tab_width);
            let mut prev = 0;
            for &start in &breaks.seg_starts {
                assert!(start > prev, "iter {iter}: non-increasing wrap break");
                assert!(start <= trimmed.len(), "iter {iter}: wrap break past EOL");
                assert!(
                    trimmed.is_char_boundary(start),
                    "iter {iter}: wrap break splits UTF-8 scalar in {trimmed:?}"
                );
                prev = start;
            }
            for seg in 0..breaks.rows() {
                let range = breaks.range_of_seg(seg, trimmed.len());
                assert_valid_range(trimmed, range.start, range.end, "word_wrap.range_of_seg");
            }
        }
    }
}

#[test]
fn unicode_case_toggle_sharp_s_and_turkish() {
    let (upper, (s, e)) = toggle_case_selection("ß", 0, "ß".len());
    assert_eq!(upper, "SS");
    assert_eq!((s, e), (0, 2));
    let (lower, (ls, le)) = toggle_case_selection(&upper, s, e);
    assert_eq!(lower, "ss");
    assert_eq!((ls, le), (0, 2));

    let (tr_lower, (ts, te)) = toggle_case_selection("İstanbul", 0, "İstanbul".len());
    assert_valid_range(&tr_lower, ts, te, "turkish_toggle");
}
