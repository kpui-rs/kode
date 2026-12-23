// @author kongweiguang

//! Incremental syntax equivalence, language coverage, and large-offset regression tests.

use crate::{
    FastLexer, HighlightCache, HighlightSpan, Language, SyntaxBackend, SyntaxEdit, SyntaxProgress,
    SyntaxSource, TOKEN_COMMENT, TOKEN_KEYWORD, TOKEN_MARKDOWN_CODE, TOKEN_NUMBER, TOKEN_STRING,
};
use kode_buffer::{ByteOffset, DocumentRevision, Edit, EditTransaction, TextBuffer};

const LARGE_LINE_COUNT: usize = 200_000;
const OPEN_LINE: u64 = 100;
const CLOSE_LINE: u64 = 210;
const RAW_OPEN_LINE: u64 = 300;
const RAW_CLOSE_LINE: u64 = 420;

/// Builds a large repeated source file without per-line temporary allocations.
fn large_document() -> TextBuffer {
    let mut text = String::with_capacity(LARGE_LINE_COUNT * 16);
    for line in 0..LARGE_LINE_COUNT {
        if line > 0 {
            text.push('\n');
        }
        text.push_str("let value = 1;");
    }
    TextBuffer::new(&text).unwrap()
}

/// Reads a physical line's content byte range through the same source adapter as the cache.
fn source_line_range(buffer: &TextBuffer, line: u64) -> (ByteOffset, ByteOffset) {
    buffer.line_range(line).unwrap()
}

/// Compares cached state and spans while intentionally ignoring lazy-rebased line bases.
fn assert_semantic_cache_equal(left: &HighlightCache, right: &HighlightCache, line_count: u64) {
    for line in 0..line_count {
        let left_segments = left.segments(line).unwrap();
        let right_segments = right.segments(line).unwrap();
        assert_eq!(left_segments.len(), right_segments.len(), "line {line}");
        for (left_segment, right_segment) in left_segments.iter().zip(right_segments) {
            assert_eq!(left_segment.state_in, right_segment.state_in, "line {line}");
            assert_eq!(
                left_segment.state_out, right_segment.state_out,
                "line {line}"
            );
            assert_eq!(left_segment.spans, right_segment.spans, "line {line}");
        }
    }
}

/// Compares sampled lexer states throughout the full sparse checkpoint range.
fn assert_checkpoint_states_equal(left: &HighlightCache, right: &HighlightCache, line_count: u64) {
    for line in (0..line_count).step_by(64) {
        let left_states = left.checkpoint_states_at(line);
        let right_states = right.checkpoint_states_at(line);
        assert!(
            left_states.is_some(),
            "missing left checkpoint at line {line}"
        );
        assert!(
            right_states.is_some(),
            "missing right checkpoint at line {line}"
        );
        assert_eq!(left_states, right_states, "checkpoint line {line}");
    }
}

/// Enforces the K3-05 total cache budget on one completed cache snapshot.
fn assert_cache_memory_within_k3_05(cache: &HighlightCache) {
    assert!(
        cache.memory_stats().total_bytes <= 8_388_608,
        "syntax cache exceeded the K3-05 8-MiB budget: {:?}",
        cache.memory_stats()
    );
}

/// Compares far-line window output using independently sampled checkpoint input states.
fn assert_far_lex_window_equal(
    left: &HighlightCache,
    right: &HighlightCache,
    source: &TextBuffer,
    backend: &FastLexer,
) {
    for line in [50_000, 100_000, 199_999] {
        let left_states = left
            .checkpoint_states_at(line)
            .unwrap_or_else(|| panic!("missing left checkpoint at line {line}"));
        let right_states = right
            .checkpoint_states_at(line)
            .unwrap_or_else(|| panic!("missing right checkpoint at line {line}"));
        assert_eq!(left_states, right_states, "checkpoint line {line}");
        let left_window =
            HighlightCache::lex_window(source, backend, line, 0, u64::MAX, left_states.0).unwrap();
        let right_window =
            HighlightCache::lex_window(source, backend, line, 0, u64::MAX, right_states.0).unwrap();
        assert_eq!(left_window.line_base, right_window.line_base, "line {line}");
        assert_eq!(left_window.state_in, right_window.state_in, "line {line}");
        assert_eq!(left_window.state_out, right_window.state_out, "line {line}");
        assert_eq!(left_window.spans, right_window.spans, "line {line}");
    }
}

/// Inserts and removes cross-line comment and raw-string delimiters, then compares incremental and full reference output.
#[allow(
    clippy::too_many_lines,
    reason = "This acceptance test compares paired insert and delete convergence paths end to end."
)]
#[test]
fn two_hundred_thousand_line_comment_and_raw_string_edits_converge() {
    let mut buffer = large_document();
    let lexer = FastLexer::new(Language::Rust);
    let mut cache = HighlightCache::new();
    cache.full_relex(&buffer, &lexer).unwrap();
    assert_cache_memory_within_k3_05(&cache);
    let before_revision = buffer.revision();
    let (open_start, open_end) = source_line_range(&buffer, OPEN_LINE);
    let (close_start, _) = source_line_range(&buffer, CLOSE_LINE);
    let (raw_open_start, raw_open_end) = source_line_range(&buffer, RAW_OPEN_LINE);
    let (raw_close_start, _) = source_line_range(&buffer, RAW_CLOSE_LINE);
    let transaction = EditTransaction::new(
        before_revision,
        vec![
            Edit::new(open_end, open_end, " /*"),
            Edit::new(close_start, close_start, "*/ "),
            Edit::new(raw_open_end, raw_open_end, " r#\""),
            Edit::new(raw_close_start, raw_close_start, "\"# "),
        ],
        None,
        None,
    );
    buffer.apply_transaction(&transaction).unwrap();
    let inserted_revision = buffer.revision();
    let typing_edits = [
        (OPEN_LINE, open_end.0 - open_start.0, 3),
        (CLOSE_LINE, 0, 3),
        (RAW_OPEN_LINE, raw_open_end.0 - raw_open_start.0, 4),
        (RAW_CLOSE_LINE, 0, 3),
    ];
    for (line, column, inserted) in typing_edits {
        let start = u32::try_from(column).unwrap();
        cache.on_typing_frame(
            inserted_revision,
            SyntaxEdit::new(line, start, start, inserted, line + 1),
            90..430,
        );
    }
    cache.schedule_edit(inserted_revision, OPEN_LINE, RAW_CLOSE_LINE + 1);
    assert_eq!(cache.metrics().total_relexed_lines, 0);

    let mut processed = 0_usize;
    let mut final_progress = SyntaxProgress::default();
    while !final_progress.completed {
        final_progress = cache
            .step(&buffer, &lexer, inserted_revision, 2_048)
            .unwrap();
        processed += final_progress.processed_lines;
    }
    assert!(final_progress.converged);
    assert!(processed <= 400);
    let mut reference = HighlightCache::new();
    reference.full_relex(&buffer, &lexer).unwrap();
    assert_cache_memory_within_k3_05(&cache);
    assert_cache_memory_within_k3_05(&reference);
    assert_semantic_cache_equal(&cache, &reference, 1_024);
    assert_checkpoint_states_equal(&cache, &reference, LARGE_LINE_COUNT as u64);
    assert_far_lex_window_equal(&cache, &reference, &buffer, &lexer);

    let current_revision = buffer.revision();
    let (new_open_start, new_open_end) = source_line_range(&buffer, OPEN_LINE);
    let (new_close_start, _) = source_line_range(&buffer, CLOSE_LINE);
    let (new_raw_open_start, new_raw_open_end) = source_line_range(&buffer, RAW_OPEN_LINE);
    let (new_raw_close_start, _) = source_line_range(&buffer, RAW_CLOSE_LINE);
    let delete = EditTransaction::new(
        current_revision,
        vec![
            Edit::new(new_open_end.checked_sub(3).unwrap(), new_open_end, ""),
            Edit::new(new_close_start, new_close_start.checked_add(3).unwrap(), ""),
            Edit::new(
                new_raw_open_end.checked_sub(4).unwrap(),
                new_raw_open_end,
                "",
            ),
            Edit::new(
                new_raw_close_start,
                new_raw_close_start.checked_add(3).unwrap(),
                "",
            ),
        ],
        None,
        None,
    );
    buffer.apply_transaction(&delete).unwrap();
    let deleted_revision = buffer.revision();
    let typing_edits = [
        (OPEN_LINE, new_open_end.0 - new_open_start.0 - 3, 3, 0),
        (CLOSE_LINE, 0, 3, 0),
        (
            RAW_OPEN_LINE,
            new_raw_open_end.0 - new_raw_open_start.0 - 4,
            4,
            0,
        ),
        (RAW_CLOSE_LINE, 0, 3, 0),
    ];
    for (line, column, removed, inserted) in typing_edits {
        let start = u32::try_from(column).unwrap();
        cache.on_typing_frame(
            deleted_revision,
            SyntaxEdit::new(line, start, start + removed, inserted, line + 1),
            90..430,
        );
    }
    cache.schedule_edit(deleted_revision, OPEN_LINE, RAW_CLOSE_LINE + 1);
    let mut deletion_lines = 0_usize;
    loop {
        let progress = cache
            .step(&buffer, &lexer, deleted_revision, 2_048)
            .unwrap();
        deletion_lines += progress.processed_lines;
        if progress.completed {
            assert!(progress.converged);
            break;
        }
    }
    let mut deleted_reference = HighlightCache::new();
    deleted_reference.full_relex(&buffer, &lexer).unwrap();
    assert_cache_memory_within_k3_05(&cache);
    assert_cache_memory_within_k3_05(&deleted_reference);
    assert_semantic_cache_equal(&cache, &deleted_reference, 1_024);
    assert_checkpoint_states_equal(&cache, &deleted_reference, LARGE_LINE_COUNT as u64);
    assert_far_lex_window_equal(&cache, &deleted_reference, &buffer, &lexer);
    assert!(deletion_lines <= 400);
    report_convergence_lines(processed, deletion_lines);
}

/// Prints deterministic convergence work counts for the release acceptance gate.
#[allow(
    clippy::print_stdout,
    reason = "The release acceptance gate reports the incremental lexer work count."
)]
fn report_convergence_lines(inserted: usize, deleted: usize) {
    println!("WP23_SYNTAX_CONVERGENCE_LINES={inserted}+{deleted}");
}

/// Verifies that a newer source revision aborts an old scheduled chunk before any lexing.
#[test]
fn stale_document_revision_aborts_before_processing_a_chunk() {
    let mut buffer = TextBuffer::new("let value = 1;\nlet next = 2;").unwrap();
    let lexer = FastLexer::new(Language::Rust);
    let mut cache = HighlightCache::new();
    cache.full_relex(&buffer, &lexer).unwrap();
    let stale_revision = buffer.revision();
    cache.schedule_edit(stale_revision, 0, 1);
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(0), "// newer\n")
        .unwrap();
    let before = cache.metrics().total_relexed_lines;
    let progress = cache.step(&buffer, &lexer, stale_revision, 2_048).unwrap();
    assert!(progress.aborted_stale);
    assert_eq!(progress.processed_lines, 0);
    assert_eq!(cache.metrics().total_relexed_lines, before);
}

/// Exercises every built-in language with tokens and multiline syntax appropriate to its grammar.
#[allow(
    clippy::too_many_lines,
    reason = "The language table and token assertions form one compact conformance matrix."
)]
#[test]
fn built_in_languages_recognize_tokens_and_multiline_constructs() {
    let fixtures = [
        (
            "src/main.rs",
            "fn main() { let s = r#\"text\"#; /* note */ let n = 42; }",
            true,
            true,
        ),
        (
            "src/main.c",
            "int main() { char *s = \"text\"; /* note */ return 42; }",
            true,
            true,
        ),
        (
            "src/main.cpp",
            "int main() { const char *s = \"text\"; // note\n return 42; }",
            true,
            true,
        ),
        (
            "src/main.js",
            "const s = `text`; // note\nlet n = 42;",
            true,
            true,
        ),
        (
            "src/main.ts",
            "const s: string = \"text\"; /* note */ let n = 42;",
            true,
            true,
        ),
        (
            "src/main.py",
            "def main():\n s = \"\"\"text\nstill text\"\"\"\n # note\n n = 42",
            true,
            true,
        ),
        (
            "src/main.go",
            "func main() { s := `text`; // note\n var n = 42 }",
            true,
            true,
        ),
        (
            "src/data.json",
            "{\"name\": \"text\", \"count\": 42, \"valid\": true} // note",
            true,
            true,
        ),
        (
            "Cargo.toml",
            "name = \"text\"\nenabled = true\ncount = 42 # note\nvalue = \"\"\"multi\nline\"\"\"",
            true,
            true,
        ),
        (
            "README.md",
            "# title\n```rust\nfn main() { let n = 42; }\n```",
            false,
            false,
        ),
        (
            "script.sh",
            "if echo \"text\"; then # note\n n=42\nfi",
            true,
            true,
        ),
        (
            "query.sql",
            "SELECT 'text', 42 -- note\n/* block\nstill comment */",
            true,
            true,
        ),
        (
            "style.css",
            "body { color: \"red\"; /* note\nstill comment */ width: 42px }",
            false,
            true,
        ),
        (
            "index.html",
            "<!-- note\nstill comment -->\n<div title=\"text\">42</div>",
            false,
            true,
        ),
    ];
    for (path, text, expects_keyword, expects_standard_tokens) in fixtures {
        let language = Language::from_path(path).unwrap();
        let lexer = FastLexer::new(language);
        let mut state = crate::LexerState::INITIAL;
        let mut saw_keyword = false;
        let mut saw_string = false;
        let mut saw_comment = false;
        let mut saw_number = false;
        let mut saw_markdown = false;
        let mut saw_tag = false;
        for line in text.lines() {
            let mut spans = Vec::new();
            state = lexer.tokenize_line(line, state, &mut spans);
            saw_keyword |= spans.iter().any(|span| span.token_kind == TOKEN_KEYWORD);
            saw_string |= spans.iter().any(|span| span.token_kind == TOKEN_STRING);
            saw_comment |= spans.iter().any(|span| span.token_kind == TOKEN_COMMENT);
            saw_number |= spans.iter().any(|span| span.token_kind == TOKEN_NUMBER);
            saw_markdown |= spans
                .iter()
                .any(|span| span.token_kind == TOKEN_MARKDOWN_CODE);
            saw_tag |= spans.iter().any(|span| span.token_kind == crate::TOKEN_TAG);
        }
        if expects_keyword {
            assert!(saw_keyword, "{path} keyword");
        }
        if expects_standard_tokens {
            assert!(saw_string, "{path} string");
            assert!(saw_comment, "{path} comment");
            assert!(saw_number, "{path} number");
        }
        if language == Language::Markdown {
            assert!(saw_markdown, "{path} fenced code");
        }
        if language == Language::Html {
            assert!(saw_tag, "{path} tag");
        }
    }
}

/// Proves 64-KiB window bases and `HighlightSpan` resolution stay exact past five GiB.
#[test]
fn long_single_line_uses_64k_windows_and_keeps_five_gib_offsets() {
    let source = SparseLineSource {
        length: 6 * 1024 * 1024 * 1024,
    };
    let base = 5 * 1024 * 1024 * 1024;
    let line = HighlightCache::lex_window(
        &source,
        &FastLexer::new(Language::Rust),
        0,
        base,
        8,
        crate::LexerState::INITIAL,
    )
    .unwrap();
    assert_eq!(line.line_base, ByteOffset(base));
    let keyword = line
        .spans
        .iter()
        .find(|span| span.token_kind == TOKEN_KEYWORD)
        .copied()
        .unwrap();
    let (start, end) = keyword.to_document_range(line.line_base).unwrap();
    assert_eq!(start, ByteOffset(base));
    assert_eq!(end, ByteOffset(base + 3));
}

/// Verifies split `CRLF` input and standalone carriage returns create no extra source rows.
#[test]
fn full_relex_stream_handles_chunk_split_crlf_and_standalone_cr() {
    let mut text = String::with_capacity(256 * 1024 + 32);
    text.push_str(&"a".repeat(256 * 1024 - 1));
    text.push_str("\r\nlet value = 42;");
    let crlf_buffer = TextBuffer::new(&text).unwrap();
    let mut cache = HighlightCache::new();
    cache
        .full_relex(&crlf_buffer, &FastLexer::new(Language::Rust))
        .unwrap();
    assert_eq!(crlf_buffer.line_count(), 2);
    assert!(cache.segments(0).is_some());
    assert!(cache.segments(1).is_some());
    assert!(cache.segments(2).is_none());
    assert_eq!(
        cache.line(1).map(|line| line.line_base),
        Some(ByteOffset(256_u64 * 1024 + 1))
    );

    let carriage_buffer = TextBuffer::new("one\rtwo\rthree").unwrap();
    cache
        .full_relex(&carriage_buffer, &FastLexer::new(Language::Rust))
        .unwrap();
    assert_eq!(carriage_buffer.line_count(), 3);
    assert!(cache.segments(0).is_some());
    assert!(cache.segments(1).is_some());
    assert!(cache.segments(2).is_some());
    assert!(cache.segments(3).is_none());
}

/// Sparse test source exposes a multi-gigabyte logical line without allocating its contents.
#[derive(Debug)]
struct SparseLineSource {
    length: u64,
}

impl SyntaxSource for SparseLineSource {
    /// Returns a stable revision for the synthetic source.
    fn revision(&self) -> DocumentRevision {
        DocumentRevision::new(7)
    }

    /// Reports the full sparse byte length.
    fn byte_len(&self) -> u64 {
        self.length
    }

    /// Reports one physical line spanning the synthetic file.
    fn line_count(&self) -> u64 {
        1
    }

    /// Returns the full sparse line bounds.
    fn line_range(&self, line: u64) -> Result<(ByteOffset, ByteOffset), crate::SyntaxError> {
        (line == 0)
            .then_some((ByteOffset::ZERO, ByteOffset(self.length)))
            .ok_or(crate::SyntaxError::LineOutOfBounds(line))
    }

    /// Returns a small valid token sample regardless of the requested absolute window.
    fn read_range(
        &self,
        start: ByteOffset,
        end: ByteOffset,
    ) -> Result<Vec<u8>, crate::SyntaxError> {
        let length = usize::try_from(end.0.saturating_sub(start.0)).unwrap_or(0);
        let sample = b"let x=7;";
        Ok(sample.iter().copied().cycle().take(length).collect())
    }
}

/// Confirms the test file keeps the 64-bit base outside any 32-bit span coordinate.
#[test]
fn highlight_span_abi_remains_twelve_bytes() {
    assert_eq!(size_of::<HighlightSpan>(), 12);
}
