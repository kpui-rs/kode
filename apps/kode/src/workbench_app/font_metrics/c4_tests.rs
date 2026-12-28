// @author kongweiguang
#![deny(unsafe_code)]

//! C4 acceptance tests: single-source [`TextMetrics`] across scales, sizes, and families,
//! terminal `$COLUMNS`/`$LINES`/grid/PTY consistency, and a source guard proving the removed
//! `7.0`/`8.5` character-width guesswork never returns to the editor/terminal geometry paths.

use kode_editor::selection_gesture::{RowMetrics, RowXLayout};
use kode_terminal::driver::TerminalTransport;
use kpui::types::text_span::compute_grapheme_boundaries;

use super::TextMetrics;
use crate::workbench_app::terminal::TerminalSlot;

/// Representative line mixing ASCII, a tab, CJK, emoji, and a combining mark.
const MIXED_LINE: &str = "a\tb\u{4E2D}c\u{1F600} d e\u{0301}f \u{65E5}\u{672C}\u{8A9E}\ttail";

/// Deterministic xorshift64* generator so the 500-sample sweeps are reproducible.
struct Rng(u64);

impl Rng {
    const fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Returns a uniform `f64` in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn is_zero_width(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200B..=0x200D | 0xFE00..=0xFE0F
    )
}

fn is_wide(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x2FFFD
            | 0x30000..=0x3FFFD
    )
}

/// Independent cell-width model (ASCII 1, wide 2, tab to next stop, combining 0).
fn cluster_cells(slice: &str, col: usize, tab_width: usize) -> usize {
    if slice == "\t" {
        return tab_width - (col % tab_width);
    }
    if matches!(slice, "\r\n" | "\n" | "\r") {
        return 0;
    }
    if slice.chars().all(is_zero_width) {
        return 0;
    }
    if slice.chars().any(is_wide) { 2 } else { 1 }
}

/// Total display cells of `line` under the same independent model.
fn line_cells(line: &str, tab_width: usize) -> usize {
    let bounds = compute_grapheme_boundaries(line);
    let mut col = 0usize;
    for pair in bounds.windows(2) {
        col += cluster_cells(&line[pair[0]..pair[1]], col, tab_width);
    }
    col
}

/// Independent byte-boundary model with half-cell affinity, mirroring the shared `RowXLayout`.
fn expected_byte(line: &str, cell_w: f64, x: f64) -> usize {
    let bounds = compute_grapheme_boundaries(line);
    if !x.is_finite() || x <= 0.0 {
        return 0;
    }
    let mut col = 0usize;
    let mut last_end = line.len();
    for pair in bounds.windows(2) {
        let slice = &line[pair[0]..pair[1]];
        let width = cluster_cells(slice, col, 4);
        let x0 = col as f64 * cell_w;
        let x1 = (col + width) as f64 * cell_w;
        last_end = pair[1];
        if x < x0 {
            return pair[0];
        }
        if x <= x1 {
            let mid = (x0 + x1) * 0.5;
            return if x <= mid { pair[0] } else { pair[1] };
        }
        col += width;
    }
    last_end
}

fn metrics_for(metrics: TextMetrics) -> RowMetrics {
    RowMetrics {
        cell_width_px: f64::from(metrics.cell_width_px()),
        line_height_px: f64::from(metrics.line_height_px()),
        tab_width: 4,
        wrap_columns: None,
    }
}

#[test]
fn five_hundred_random_boundary_hits_match_independent_model_across_scales_sizes_families() {
    const FAMILIES: [&str; 2] = ["JetBrains Mono", "Cascadia Mono"];
    const SIZES: [f32; 3] = [12.0, 14.0, 16.0];
    const SCALES: [f32; 3] = [1.0, 1.25, 1.5];
    let mut rng = Rng::new(0x9E37_79B9_7F4A_7C15);
    let total_cells = line_cells(MIXED_LINE, 4);
    let mut checked = 0usize;
    for family in FAMILIES {
        for size in SIZES {
            for scale in SCALES {
                let metrics = TextMetrics::for_family_at_scale(family, size, scale);
                let cell = f64::from(metrics.cell_width_px());
                assert!(cell > 0.0, "family={family} size={size} scale={scale}");
                let layout = RowXLayout::build(MIXED_LINE, metrics_for(metrics));
                let end_x = total_cells as f64 * cell;
                for _ in 0..500 {
                    let x = rng.unit() * (end_x + 2.0 * cell);
                    let got = layout.byte_at_x(0, x);
                    let want = expected_byte(MIXED_LINE, cell, x);
                    assert_eq!(
                        got, want,
                        "boundary mismatch family={family} size={size} scale={scale} x={x}"
                    );
                    assert!(
                        MIXED_LINE.is_char_boundary(got),
                        "non-boundary byte {got} for family={family} size={size} scale={scale}"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(
        checked,
        500 * 18,
        "expected 500 samples per scale/size/family combo"
    );
}

#[test]
fn scale_sweep_keeps_same_character_for_proportional_offsets() {
    // A pointer at the same fractional position must resolve to the same character regardless
    // of the 100/125/150% DPI scale, because paint and hit-test read the same TextMetrics.
    const FAMILY: &str = "JetBrains Mono";
    const SIZE: f32 = 14.0;
    let base = TextMetrics::for_family_at_scale(FAMILY, SIZE, 1.0);
    let base_cells = line_cells(MIXED_LINE, 4) as f64;
    let base_layout = RowXLayout::build(MIXED_LINE, metrics_for(base));
    let base_end = base_cells * f64::from(base.cell_width_px());
    let mut rng = Rng::new(0xDEAD_BEEF_CAFE_F00D);
    for scale in [1.25_f32, 1.5] {
        let scaled = TextMetrics::for_family_at_scale(FAMILY, SIZE, scale);
        let scaled_layout = RowXLayout::build(MIXED_LINE, metrics_for(scaled));
        let scaled_end = base_cells * f64::from(scaled.cell_width_px());
        for _ in 0..200 {
            let u = rng.unit();
            let base_byte = base_layout.byte_at_x(0, u * base_end);
            let scaled_byte = scaled_layout.byte_at_x(0, u * scaled_end);
            assert_eq!(
                base_byte, scaled_byte,
                "scale {scale} drifted at fraction {u}"
            );
        }
    }
}

#[test]
fn terminal_columns_lines_grid_and_pty_dimensions_agree() {
    let metrics = TextMetrics::for_font_size(14.0);
    let content_w = 1360.0_f32;
    let pad = 8.0_f32;
    let expected_cols = metrics.columns_for_width(content_w - pad).clamp(20, 400);
    // Rows come from committed content height divided by the shared line height.
    let content_h = metrics.line_height_px() * 30.0;
    let expected_rows = metrics.rows_for_height(content_h);
    assert_eq!(
        expected_cols,
        ((content_w - pad) / metrics.cell_width_px()).floor() as usize
    );
    assert_eq!(expected_rows, 30);

    let mut slot = TerminalSlot::new();
    let id = slot
        .open(TerminalTransport::LoopbackForTests)
        .unwrap_or_else(|error| panic!("loopback open failed: {error}"));
    let cols = u16::try_from(expected_cols).unwrap_or_else(|_| panic!("cols overflow"));
    let rows = u16::try_from(expected_rows).unwrap_or_else(|_| panic!("rows overflow"));
    slot.resize_active(cols, rows);
    assert_eq!(slot.desired_size(), (cols, rows), "$COLUMNS/$LINES drift");
    assert_eq!(
        slot.last_synced_resize(),
        Some((id, cols, rows)),
        "PTY grid not synced to $COLUMNS/$LINES"
    );
}

#[test]
fn settings_preview_metrics_do_not_mutate_live_metrics() {
    // A Settings preview builds a temporary TextMetrics value; it never shares mutable state with
    // the live editor, so constructing it must agree with an independent size and carry no live
    // font generation. This is inherently race-free because nothing global is read or written.
    let config20 = kode_core::workbench::EditorFontConfig {
        family: "Consolas".to_string(),
        size_px: 20,
        ..kode_core::workbench::EditorFontConfig::default()
    };
    let config10 = kode_core::workbench::EditorFontConfig {
        family: "Consolas".to_string(),
        size_px: 10,
        ..kode_core::workbench::EditorFontConfig::default()
    };
    let preview20 = TextMetrics::preview_from_config(&config20, 20);
    let preview10 = TextMetrics::preview_from_config(&config10, 10);
    assert_eq!(
        preview20.font_generation(),
        0,
        "preview must not inherit live generation"
    );
    assert_eq!(
        preview20.line_height_px(),
        crate::theme::metrics::code_line_height_px(20.0)
    );
    assert!(
        preview20.cell_width_px() > preview10.cell_width_px(),
        "larger preview size must measure a wider cell"
    );
    assert!(preview20.line_height_px() > preview10.line_height_px());
}

#[test]
fn no_cell_width_guess_constants_remain_in_editor_terminal_geometry() {
    let root = env!("CARGO_MANIFEST_DIR");
    let guarded = [
        "src/workbench_app.rs",
        "src/workbench_app/terminal_geometry.rs",
        "src/workbench_app/emit/editor.rs",
        "src/workbench_app/emit/editor/helpers.rs",
        "src/workbench_app/input/editor/pointer/hit.rs",
        "src/workbench_app/input/editor/pointer/session.rs",
        "src/workbench_app/input/pointer_terminal.rs",
        "src/workbench_app/input/ime_area.rs",
        "src/workbench_app/emit/bottom/terminal/projection.rs",
        "src/workbench_app/emit/bottom/terminal/split.rs",
        "src/workbench_app/controller/view/pane_heights.rs",
        "src/workbench_app/controller/view/projection.rs",
    ];
    for relative in guarded {
        let path = std::path::Path::new(root).join(relative);
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {} failed: {error}", path.display()));
        for banned in ["/ 8.5", "/8.5", "/ 7.0", "/7.0"] {
            assert!(
                !source.contains(banned),
                "character-width guess {banned:?} still present in {relative}"
            );
        }
    }
}
