// @author kongweiguang

//! Tests for viewport-bounded source reads and grapheme-safe syntax projection.

use kpui::prelude::{StyleId, TextPaintSpan, validate_text_paint_spans};

use super::*;

#[test]
fn rust_emits_real_spans_and_unknown_extensions_are_plain_text() {
    let mut state = LexerState::INITIAL;
    let rust = syntax_line("src/main.rs", "fn main() { let n = 42; }", &mut state)
        .unwrap_or_else(|error| panic!("Rust spans failed: {error}"));
    assert!(rust.iter().any(|span| span.kind == SyntaxKind::Keyword));
    assert!(rust.iter().any(|span| span.kind == SyntaxKind::Function));
    assert!(rust.iter().any(|span| span.kind == SyntaxKind::Number));
    let plain = syntax_line("file.xyz", "fn main() { let n = 42; }", &mut state)
        .unwrap_or_else(|error| panic!("plain spans failed: {error}"));
    assert!(plain.iter().all(|span| span.kind == SyntaxKind::Body));
    assert_eq!(language_label("file.xyz"), "Plain Text");
    assert_eq!(language_label("main.rs"), "Rust");
}

#[test]
fn supplemental_roles_never_override_comments_or_strings() {
    let mut state = LexerState::INITIAL;
    let comment = syntax_line("main.rs", "// fn fake", &mut state)
        .unwrap_or_else(|error| panic!("comment spans failed: {error}"));
    assert!(comment.iter().all(|span| span.kind == SyntaxKind::Comment));
    let string = syntax_line("main.rs", "let s = \"fn fake\";", &mut state)
        .unwrap_or_else(|error| panic!("string spans failed: {error}"));
    assert!(!string.iter().any(|span| span.kind == SyntaxKind::Function));
    assert!(string.iter().any(|span| span.kind == SyntaxKind::String));
    let attribute = syntax_line("main.rs", "#[derive(Debug)]", &mut state)
        .unwrap_or_else(|error| panic!("attribute spans failed: {error}"));
    assert!(
        attribute.iter().all(|span| span.kind == SyntaxKind::Body),
        "annotations must stay body-colored: {attribute:?}"
    );
}

#[test]
fn span_edges_never_split_a_grapheme_cluster() {
    let text = "fn main() { let s = \"e\u{301}\"; }";
    let mut state = LexerState::INITIAL;
    let spans = syntax_line("main.rs", text, &mut state)
        .unwrap_or_else(|error| panic!("cluster spans failed: {error}"));
    let boundaries = compute_grapheme_boundaries(text);
    let paint: Vec<_> = spans
        .iter()
        .map(|span| {
            assert!(boundaries.contains(&(span.start_byte as usize)));
            assert!(boundaries.contains(&(span.end_byte as usize)));
            TextPaintSpan::new(span.start_byte, span.end_byte, StyleId::DEFAULT)
        })
        .collect();
    validate_text_paint_spans(text, &paint, &boundaries)
        .unwrap_or_else(|error| panic!("paint spans were rejected: {error}"));
}

#[test]
fn visible_reader_has_no_twenty_line_or_240_character_cap() {
    let source = format!(
        "{}\n{}",
        "x".repeat(300),
        (0..30)
            .map(|n| format!("let n{n} = {n};\n"))
            .collect::<String>()
    );
    let buffer =
        TextBuffer::new(&source).unwrap_or_else(|error| panic!("test buffer failed: {error}"));
    let lines = visible_editor_lines(&buffer, "main.rs", 40)
        .unwrap_or_else(|error| panic!("visible read failed: {error}"));
    assert_eq!(lines.len(), 32);
    assert_eq!(lines[0].text.len(), 300);
}

#[test]
fn scrolling_into_block_comment_preserves_comment_state() {
    let source = "/* start\nmiddle line\nstill comment\n*/\nfn after() {}\n";
    let buffer =
        TextBuffer::new(source).unwrap_or_else(|error| panic!("test buffer failed: {error}"));
    let lines = visible_editor_lines_from(&buffer, "main.rs", 2, 3)
        .unwrap_or_else(|error| panic!("scrolled read failed: {error}"));
    assert_eq!(lines[0].text, "still comment");
    assert!(
        lines[0]
            .spans
            .iter()
            .all(|span| span.kind == SyntaxKind::Comment)
    );
    assert!(
        lines[2]
            .spans
            .iter()
            .any(|span| span.kind == SyntaxKind::Keyword)
    );
}

#[test]
fn huge_single_line_is_bounded_to_max_slice_bytes() {
    let source = format!("fn big() {{ let s = \"{}\"; }}", "a".repeat(200_000));
    let buffer =
        TextBuffer::new(&source).unwrap_or_else(|error| panic!("test buffer failed: {error}"));
    let slice = read_line_slice(&buffer, 0, 0, 120, None)
        .unwrap_or_else(|error| panic!("bounded slice read failed: {error}"));
    assert!(slice.slice_applied);
    assert!(slice.text.len() <= MAX_LINE_SLICE_BYTES);
    assert_eq!(slice.slice_start_col, 0);
}

#[test]
fn huge_ascii_line_anchor_keeps_tail_edit_in_slice() {
    let source = format!("{}X", "a".repeat(10_000));
    let buffer =
        TextBuffer::new(&source).unwrap_or_else(|error| panic!("test buffer failed: {error}"));
    let slice = read_line_slice(&buffer, 0, 9_942, 60, Some(source.len() as u64))
        .unwrap_or_else(|error| panic!("tail slice read failed: {error}"));
    assert!(slice.slice_applied);
    assert!(slice.text.len() <= MAX_LINE_SLICE_BYTES);
    assert!(
        slice.text.ends_with('X'),
        "expected tail slice ending with X"
    );
    assert_eq!(slice.slice_start_byte, 9_942);
    assert_eq!(slice.slice_start_col, 9_942);
}

/// P1-04: cursor past 8 KiB on 40x257-byte grapheme clusters shifts slice start at a cluster boundary.
#[test]
fn p1_04_cursor_past_8kb_combining_clusters_keeps_typed_x_in_emitted_slice() {
    let cluster = format!("e{}", "\u{0301}".repeat(128));
    assert_eq!(cluster.len(), 257);
    let line = format!("{}X", cluster.repeat(40));
    assert_eq!(line.len(), 10_281);
    let buffer =
        TextBuffer::new(&line).unwrap_or_else(|error| panic!("test buffer failed: {error}"));
    let lines = visible_editor_lines_window(
        &buffer,
        "combining.txt",
        LineWindow {
            start_line: 0,
            max_lines: 4,
            start_col: 0,
            max_cols: 120,
            cursor_offset: Some(line.len() as u64),
        },
    )
    .unwrap_or_else(|error| panic!("projected window failed: {error}"));
    assert_eq!(lines.len(), 1);
    let projected = &lines[0];
    assert!(projected.slice_applied);
    assert_eq!(projected.slice_start_col, 0);
    assert_eq!(projected.slice_start_byte % 257, 0);
    assert!(projected.text.len() <= MAX_LINE_SLICE_BYTES);
    assert!(
        projected.text.ends_with('X'),
        "expected emitted slice to contain active edit X"
    );
    assert_eq!(projected.cursor_in_slice, Some(projected.text.len()));
    let scroll = crate::workbench_app::emit::resolve_line_scroll_col(projected, 0, 20);
    let (clipped, _) =
        crate::workbench_app::emit::clip_line_window(&projected.text, &projected.spans, scroll, 20);
    assert!(
        clipped.ends_with('X'),
        "expected narrow clipped window to contain active edit X"
    );
}

/// P1-04: pressing End on an 8,193-byte single grapheme cluster retains the cluster in the slice.
#[test]
fn p1_04_8193_byte_single_cluster_end_retains_cluster() {
    let cluster = format!("e{}", "\u{0301}".repeat(4_096));
    assert_eq!(cluster.len(), 8_193);
    let buffer =
        TextBuffer::new(&cluster).unwrap_or_else(|error| panic!("test buffer failed: {error}"));
    let slice = read_line_slice(&buffer, 0, 0, 120, Some(cluster.len() as u64))
        .unwrap_or_else(|error| panic!("slice read failed: {error}"));
    assert!(slice.slice_applied);
    assert_eq!(slice.slice_start_byte, 0);
    assert_eq!(slice.text, cluster);
    assert_eq!(compute_grapheme_boundaries(&slice.text).len(), 2);

    let lines = visible_editor_lines_window(
        &buffer,
        "cluster.txt",
        LineWindow {
            start_line: 0,
            max_lines: 4,
            start_col: 0,
            max_cols: 120,
            cursor_offset: Some(cluster.len() as u64),
        },
    )
    .unwrap_or_else(|error| panic!("projected window failed: {error}"));
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, cluster);
    assert_eq!(lines[0].cursor_in_slice, Some(cluster.len()));
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Complete 21-language role matrix table"
)]
fn wp_p3_shader_and_core_languages_emit_distinct_syntax_roles() {
    let cases: [(&str, &str, &[SyntaxKind]); 21] = [
        (
            "welcome.rs",
            "fn main() { let project = \"kode\"; }",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::String,
            ],
        ),
        (
            "quad.hlsl",
            "float4 main(float2 uv : TEXCOORD0) : SV_Target { return tex.Sample(s, uv); }",
            &[SyntaxKind::Type, SyntaxKind::Tag, SyntaxKind::Keyword],
        ),
        (
            "common.hlsl",
            "#include \"shared.hlsli\"",
            &[SyntaxKind::Keyword, SyntaxKind::String],
        ),
        (
            "shader.frag",
            "uniform sampler2D tex; vec4 c = texture(tex, uv); // note",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Type,
                SyntaxKind::Tag,
                SyntaxKind::Comment,
            ],
        ),
        (
            "pass.wgsl",
            "@vertex fn vs_main() -> vec4<f32> { return vec4(1.0); }",
            &[
                SyntaxKind::Tag,
                SyntaxKind::Keyword,
                SyntaxKind::Type,
                SyntaxKind::Number,
            ],
        ),
        (
            "main.rs",
            "pub fn run(x: u32) -> bool { x > 0 }",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::Type,
                SyntaxKind::Number,
            ],
        ),
        ("Cargo.toml", "[workspace]", &[SyntaxKind::Tag]),
        (
            "Cargo.toml",
            "resolver = \"2\" # v2",
            &[SyntaxKind::Tag, SyntaxKind::String, SyntaxKind::Comment],
        ),
        (
            "Cargo.toml",
            "enabled = true",
            &[SyntaxKind::Tag, SyntaxKind::Keyword],
        ),
        (
            "data.json",
            "{\"ok\": true, \"count\": 42}",
            &[SyntaxKind::String, SyntaxKind::Keyword, SyntaxKind::Number],
        ),
        ("README.md", "# Heading", &[SyntaxKind::MarkdownCode]),
        (
            "index.html",
            "<div class=\"card\">hi</div>",
            &[SyntaxKind::Tag, SyntaxKind::String],
        ),
        (
            "style.css",
            "/* accent */ color: #fff;",
            &[SyntaxKind::Comment],
        ),
        (
            "app.ts",
            "export function greet(name: string): Promise<number> { return 1; }",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::Type,
                SyntaxKind::Number,
            ],
        ),
        (
            "tool.py",
            "def solve(x: int) -> str: return \"ok\" # done",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::Type,
                SyntaxKind::String,
                SyntaxKind::Comment,
            ],
        ),
        (
            "script.lua",
            "local function add(a, b) return a + 1 end -- sum",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::Number,
                SyntaxKind::Comment,
            ],
        ),
        (
            "app.rb",
            "def hi; return true; end # ruby",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::Comment,
            ],
        ),
        (
            "index.php",
            "function hello(): string { return \"hi\"; } // php",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::Type,
                SyntaxKind::String,
                SyntaxKind::Comment,
            ],
        ),
        (
            "main.swift",
            "func build() -> Int { return 7 }",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::Type,
                SyntaxKind::Number,
            ],
        ),
        (
            "build.zig",
            "pub fn main() void { const n: u32 = 1; }",
            &[
                SyntaxKind::Keyword,
                SyntaxKind::Function,
                SyntaxKind::Type,
                SyntaxKind::Number,
            ],
        ),
        (
            "local.env",
            "API_KEY=\"secret\" ; comment",
            &[SyntaxKind::Tag, SyntaxKind::String, SyntaxKind::Comment],
        ),
    ];
    for (path, line, expected_kinds) in cases {
        let mut state = LexerState::INITIAL;
        let spans = syntax_line(path, line, &mut state)
            .unwrap_or_else(|e| panic!("{path} tokenization failed: {e}"));
        for required in expected_kinds {
            assert!(
                spans.iter().any(|s| s.kind == *required),
                "{path} missing {required:?} in {spans:?} for `{line}`"
            );
        }
    }
}

#[test]
fn wp_p3_shebang_label_and_semantic_overlay_merge() {
    use kode_buffer::DocumentRevision;
    use kode_editor::syntax::{SemanticTokenKind, SemanticTokenSpan};

    assert_eq!(
        language_label_for("tool", Some("#!/usr/bin/env lua")),
        "Lua"
    );
    assert_eq!(
        language_label_for("cli", Some("#!/usr/bin/env ruby")),
        "Ruby"
    );
    assert_eq!(
        language_label_for("app", Some("#!/usr/bin/env python3")),
        "Python"
    );
    assert_eq!(
        language_label_for("unknown", Some("plain text")),
        "Plain Text"
    );
    assert_eq!(language_label("Welcome"), "Plain Text");

    let mut session = HighlightSession::default();
    assert_eq!(session.cache.revision(), None);
    let rev = DocumentRevision::new(3);
    let base = vec![SemanticTokenSpan {
        start_byte: 0,
        end_byte: 6,
        kind: SemanticTokenKind::Variable,
        italic: false,
        underline: false,
    }];
    session.semantic_overlay.set_line(
        rev,
        0,
        vec![SemanticTokenSpan {
            start_byte: 0,
            end_byte: 6,
            kind: SemanticTokenKind::Function,
            italic: false,
            underline: false,
        }],
    );
    let merged = session.semantic_overlay.merge_line(rev, 0, &base);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].kind, SemanticTokenKind::Function);
}
