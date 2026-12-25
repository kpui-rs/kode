// @author kongweiguang

//! WP-D2 deterministic tests: 24 OKLCH tokens, incremental convergence, folding, sticky scroll, minimap tiles, overview ruler, and color literals.

use kode_buffer::{ByteOffset, DocumentRevision, TextBuffer};

use crate::folding::{FOLD_ANIMATION_MS, FoldAnimationState, FoldLevel, FoldingMap, MAX_STICKY_SCOPES};
use crate::minimap::{
    MINIMAP_THROTTLE_MS, MinimapTile, MinimapTileCache, MinimapTileRow, MiniColor,
    OverviewRulerKind, OverviewRulerMarks, OverviewRulerMode, SCROLLBAR_HIT_PX,
    should_show_minimap,
};
use crate::syntax::{
    ColorFormat, ColorPickerState, FastLexer, HighlightCache, Language, MAX_MINIFIED_LINE_CHARS,
    MIN_CODE_CONTRAST, MIN_COMMENT_CONTRAST, RgbColor, SemanticTokenKind, SemanticTokenOverlay,
    SemanticTokenPalette, SemanticTokenSpan, SyntaxBaseColors, SyntaxEdit, SyntaxSource,
    contrast_ratio,
    detect_color_literals, format_color,
};

fn kode_dark_base() -> (SyntaxBaseColors, RgbColor) {
    (
        SyntaxBaseColors {
            text: RgbColor::new(0xDF, 0xDF, 0xE0),
            comment: RgbColor::new(0x7F, 0x8C, 0x99),
            keyword: RgbColor::new(0xF9, 0x7B, 0xB0),
            ty: RgbColor::new(0x82, 0xE6, 0xFF),
            iface: RgbColor::new(0x65, 0xDF, 0xFF),
            fn_name: RgbColor::new(0x75, 0xC2, 0xB3),
            field: RgbColor::new(0x49, 0xB0, 0xCE),
            string: RgbColor::new(0xFF, 0x80, 0x6C),
            number: RgbColor::new(0xD7, 0xC7, 0x81),
            const_val: RgbColor::new(0xFF, 0xA2, 0x45),
            attr: RgbColor::new(0xFF, 0xBF, 0x67),
            builtin: RgbColor::new(0xDB, 0xB8, 0xFF),
            macro_name: RgbColor::new(0xFF, 0x78, 0xB2),
        },
        RgbColor::new(0x29, 0x2A, 0x30),
    )
}

fn kode_light_base() -> (SyntaxBaseColors, RgbColor) {
    (
        SyntaxBaseColors {
            text: RgbColor::new(0x1F, 0x23, 0x29),
            comment: RgbColor::new(0x5D, 0x6C, 0x79),
            keyword: RgbColor::new(0x9B, 0x23, 0x93),
            ty: RgbColor::new(0x1C, 0x46, 0x4A),
            iface: RgbColor::new(0x0E, 0x6B, 0x7A),
            fn_name: RgbColor::new(0x32, 0x6D, 0x74),
            field: RgbColor::new(0x2E, 0x5F, 0x63),
            string: RgbColor::new(0xC4, 0x1A, 0x16),
            number: RgbColor::new(0x1C, 0x00, 0xCF),
            const_val: RgbColor::new(0x64, 0x38, 0x20),
            attr: RgbColor::new(0x81, 0x5F, 0x03),
            builtin: RgbColor::new(0x4B, 0x21, 0xB0),
            macro_name: RgbColor::new(0x9B, 0x23, 0x93),
        },
        RgbColor::new(0xFF, 0xFF, 0xFF),
    )
}

#[test]
fn oklch_24_tokens_meet_wcag_contrast_in_dark_and_light() {
    let (dark_base, dark_card) = kode_dark_base();
    let dark_pal = SemanticTokenPalette::derive(dark_base, dark_card, true);
    let (light_base, light_card) = kode_light_base();
    let light_pal = SemanticTokenPalette::derive(light_base, light_card, false);

    assert_eq!(SemanticTokenKind::ALL.len(), 24);
    for kind in SemanticTokenKind::ALL {
        let min = if matches!(kind, SemanticTokenKind::Comment | SemanticTokenKind::DocComment) {
            MIN_COMMENT_CONTRAST
        } else {
            MIN_CODE_CONTRAST
        };
        assert!(
            contrast_ratio(dark_pal.color(kind), dark_card) >= min,
            "dark contrast failed for {kind:?}"
        );
        assert!(
            contrast_ratio(light_pal.color(kind), light_card) >= min,
            "light contrast failed for {kind:?}"
        );
    }
}

#[test]
fn lsp_semantic_token_overlay_overrides_base_and_rejects_stale_rev() {
    let mut overlay = SemanticTokenOverlay::new();
    let r1 = DocumentRevision::new(1);
    let r2 = DocumentRevision::new(2);
    let base = vec![SemanticTokenSpan {
        start_byte: 0,
        end_byte: 10,
        kind: SemanticTokenKind::Variable,
        italic: false,
        underline: false,
    }];
    overlay.set_line(
        r1,
        5,
        vec![SemanticTokenSpan {
            start_byte: 2,
            end_byte: 6,
            kind: SemanticTokenKind::Parameter,
            italic: false,
            underline: false,
        }],
    );
    let merged = overlay.merge_line(r1, 5, &base);
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[0].kind, SemanticTokenKind::Variable);
    assert_eq!(merged[1].kind, SemanticTokenKind::Parameter);
    assert_eq!(merged[2].kind, SemanticTokenKind::Variable);
    // Stale revision falls back untouched to base lexical spans.
    assert_eq!(overlay.merge_line(r2, 5, &base), base);
}

#[test]
fn twenty_thousand_line_edit_converges_within_64_lines_and_handles_minified_cap() {
    let mut text = String::with_capacity(20_000 * 16);
    for idx in 0..20_000 {
        if idx > 0 {
            text.push('\n');
        }
        text.push_str("let v = 1;");
    }
    let mut buffer = TextBuffer::new(&text).unwrap();
    let lexer = FastLexer::new(Language::Rust);
    let mut cache = HighlightCache::new();
    cache.full_relex(&buffer, &lexer).unwrap();

    let (line_start, _) = buffer.line_range(10_000).unwrap();
    buffer
        .apply_edit(line_start, ByteOffset(line_start.0 + 10), "let x = 2;")
        .unwrap();
    let rev = buffer.revision();
    cache.on_typing_frame(rev, SyntaxEdit::new(10_000, 0, 10, 10, 10_001), 9_990..10_020);
    cache.schedule_edit(rev, 10_000, 10_001);
    let mut total_processed = 0_usize;
    let mut progress = crate::SyntaxProgress::default();
    while !progress.completed {
        progress = cache.step(&buffer, &lexer, rev, 2_048).unwrap();
        total_processed += progress.processed_lines;
    }
    assert!(
        progress.converged,
        "expected convergence: progress={progress:?}, total_processed={total_processed}"
    );
    assert!(
        total_processed <= 65,
        "expected early stop at the first 64-line checkpoint span (<= 65 inclusive lines), got {total_processed}"
    );

    // Multiline /* ... */ block comment opening propagates to closing line and converges.
    let (open_start, open_end) = buffer.line_range(10_000).unwrap();
    let (close_start, _) = buffer.line_range(10_020).unwrap();
    let tx = kode_buffer::EditTransaction::new(
        buffer.revision(),
        vec![
            kode_buffer::Edit::new(open_end, open_end, " /*"),
            kode_buffer::Edit::new(close_start, close_start, "*/ "),
        ],
        None,
        None,
    );
    buffer.apply_transaction(&tx).unwrap();
    let rev2 = buffer.revision();
    let col = u32::try_from(open_end.0 - open_start.0).unwrap();
    cache.on_typing_frame(rev2, SyntaxEdit::new(10_000, col, col, 3, 10_001), 9_990..10_030);
    cache.on_typing_frame(rev2, SyntaxEdit::new(10_020, 0, 0, 3, 10_021), 9_990..10_030);
    cache.schedule_edit(rev2, 10_000, 10_021);
    let mut progress2 = crate::SyntaxProgress::default();
    while !progress2.completed {
        progress2 = cache.step(&buffer, &lexer, rev2, 2_048).unwrap();
    }
    assert!(progress2.converged);
    let mid_line = cache.line(10_010).expect("line 10_010 cached");
    assert!(
        mid_line
            .spans
            .iter()
            .any(|s| s.token_kind == crate::TOKEN_COMMENT),
        "expected multiline comment propagation on line 10_010"
    );

    // Minified single line > 10,000 chars degrades cleanly to plain text.
    let huge = format!("let x = \"{}\";", "a".repeat(MAX_MINIFIED_LINE_CHARS + 200));
    let mut spans = Vec::new();
    let state_out = lexer.tokenize_line_capped(&huge, crate::LexerState::INITIAL, &mut spans);
    assert!(spans.is_empty());
    assert_eq!(state_out, crate::LexerState::INITIAL);
}

#[test]
fn language_detection_covers_new_extensions_and_shebangs() {
    assert_eq!(Language::from_path("Main.java"), Some(Language::Java));
    assert_eq!(Language::from_path("App.kt"), Some(Language::Kotlin));
    assert_eq!(Language::from_path("config.yaml"), Some(Language::Yaml));
    assert_eq!(Language::from_path("pom.xml"), Some(Language::Xml));
    assert_eq!(Language::from_path(".gitignore"), Some(Language::GitIgnore));
    assert_eq!(Language::from_path("build.ps1"), Some(Language::PowerShell));
    assert_eq!(Language::from_path("Program.cs"), Some(Language::CSharp));
    assert_eq!(
        Language::from_path_or_shebang("script", Some("#!/usr/bin/env python3")),
        Some(Language::Python)
    );
    assert_eq!(
        Language::from_path_or_shebang("run", Some("#!/bin/bash")),
        Some(Language::Shell)
    );
    assert_eq!(
        Language::from_path_or_shebang("tool", Some("#!/usr/bin/env pwsh")),
        Some(Language::PowerShell)
    );
    assert_eq!(Language::PowerShell.display_name(), "PowerShell");
    assert_eq!(Language::CSharp.display_name(), "C#");
}

#[test]
fn off_viewport_fold_persists_guards_raw_strings_and_tracks_sticky_scopes() {
    let mut lines = Vec::with_capacity(155);
    lines.push("fn outer() {".to_string());
    lines.push("    let raw = r#\"{\"#;".to_string());
    lines.push("    if inner() {".to_string());
    for i in 0..145 {
        lines.push(format!("        let x{i} = {i};"));
    }
    lines.push("    }".to_string());
    lines.push("}".to_string());
    let src = lines.join("\n");
    let mut map = FoldingMap::from_source_with_language(&src, Some(Language::Rust));
    // Raw string `r#"{"#` must NOT produce an extra fold region.
    assert_eq!(map.regions().len(), 2);
    assert!(map.fold(0));
    assert_eq!(map.collapsed_hidden_count(0), Some(148));
    assert_eq!(map.display_row(50), None);
    assert!(map.unfold(0));

    // Sticky scope returns enclosing ancestors ordered outermost first (capped at 4).
    let sticky = map.build_sticky_index();
    let scopes = sticky.scopes_at(80);
    assert_eq!(scopes.len(), 2);
    assert_eq!(scopes[0].header_line, 0);
    assert_eq!(scopes[1].header_line, 2);
    assert!(scopes.len() <= MAX_STICKY_SCOPES);

    // LSP foldingRange override preserves user's collapsed anchor line.
    assert!(map.fold(2));
    map.apply_lsp_ranges([(0, 149), (2, 148)]);
    assert!(map.collapsed_anchor_lines().contains(&2));

    // Deleting across collapsed header auto-expands so caret is never trapped.
    map.apply_edit(1..4, 0, 147);
    assert!(map.collapsed_anchor_lines().is_empty());

    // Fold level validation and 160ms ease-out cubic animation.
    assert!(FoldLevel::new(0).is_none());
    assert!(FoldLevel::new(8).is_none());
    let lvl = FoldLevel::new(2).unwrap();
    map.fold_level(lvl);
    let mut anim = FoldAnimationState::new();
    anim.begin(0, true, 100.0);
    let (mid, active) = anim.sample(0, 100.0 + FOLD_ANIMATION_MS * 0.5, true);
    assert!(active && mid > 0.0 && mid < 1.0);
    let (done, still_active) = anim.sample(0, 100.0 + FOLD_ANIMATION_MS, true);
    assert!(!still_active && done == 0.0);
}

#[test]
fn minimap_tile_cache_throttles_evicts_and_enforces_auto_hide_width() {
    assert!(!should_show_minimap(479.0));
    assert!(should_show_minimap(480.0));

    let mut cache = MinimapTileCache::with_limits(2, 1024 * 1024);
    let mk = |rev| MinimapTile {
        doc_rev: rev,
        rows: vec![
            MinimapTileRow {
                color: MiniColor::Code,
                density: 120,
                changed: false,
            };
            8
        ],
    };
    cache.mark_dirty_lines(1, 0, 64);
    cache.mark_dirty_lines(1, 64, 128);
    assert_eq!(cache.flush_dirty(100, false, |k| mk(k.tile_idx)), 2);
    cache.mark_dirty_lines(1, 128, 192);
    // Throttled inside 120ms window.
    assert_eq!(cache.flush_dirty(100 + MINIMAP_THROTTLE_MS - 1, false, |k| mk(k.tile_idx)), 0);
    // Flushes once interval elapses and evicts LRU tile beyond cap=2.
    assert_eq!(cache.flush_dirty(100 + MINIMAP_THROTTLE_MS, false, |k| mk(k.tile_idx)), 1);
    assert_eq!(cache.tile_count(), 2);
    assert!(cache.peek_tile(1, 0).is_none());
    assert!(cache.peek_tile(1, 2).is_some());
}

#[test]
fn overview_ruler_stays_strictly_inside_12px_in_both_modes() {
    let mut marks = OverviewRulerMarks::new();
    marks.push(0, OverviewRulerKind::GitAdd);
    marks.push(50, OverviewRulerKind::GitMod);
    marks.push(99, OverviewRulerKind::Error);
    marks.push(25, OverviewRulerKind::Warning);
    marks.push(75, OverviewRulerKind::SearchHit);

    for mode in [OverviewRulerMode::Editor, OverviewRulerMode::Diff] {
        let rects = marks.layout(100, 200.0, mode);
        assert_eq!(rects.len(), 5);
        for rect in rects {
            assert!(rect.x_px >= 0.0);
            assert!(rect.x_px + rect.w_px <= SCROLLBAR_HIT_PX);
            assert!(rect.y_px >= 0.0 && rect.y_px + rect.h_px <= 200.0);
        }
    }
}

#[test]
fn inline_color_literals_round_trip_and_skip_minified_lines() {
    let line = "let accent = \"#1A6FD6\"; // ok";
    let found = detect_color_literals(line);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].format, ColorFormat::Hex);
    let mut picker = ColorPickerState::open_for(0, &found[0]);
    let rgb = format_color(picker.color, ColorFormat::Rgb);
    assert_eq!(rgb, "rgb(26, 111, 214)");
    let hsl = format_color(picker.color, ColorFormat::Hsl);
    assert!(hsl.starts_with("hsl("));
    let oklch = format_color(picker.color, ColorFormat::Oklch);
    assert!(oklch.starts_with("oklch("));

    picker.set_format(ColorFormat::Hex);
    let (updated, caret) = picker.apply_to_line(line).unwrap();
    assert_eq!(updated, line);
    assert_eq!(caret, found[0].byte_range.end);

    // Minified >10k line returns empty.
    let huge = format!("{} #FF0000;", " ".repeat(MAX_MINIFIED_LINE_CHARS + 50));
    assert!(detect_color_literals(&huge).is_empty());
}
