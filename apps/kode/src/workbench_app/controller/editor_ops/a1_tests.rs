// @author kongweiguang
#![deny(unsafe_code)]

//! A1 regressions: edit deltas, deferred rebuild equivalence, multi-edit composition, and zero-read typing.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_buffer::{ByteOffset, TextBuffer};
use kode_core::services::DocumentId;
use kode_editor::{
    FoldingMap, GrammarError, GrammarRegistry, Language, LanguageDefinition, LocalSymbolIndex,
    SymbolKind, SyntaxProvider,
};

use super::super::KodeWorkbench;
use super::FindOptions;
use crate::workbench_app::editor::read_audit;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-a1-{label}-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap_or_else(|e| panic!("temp dir failed: {e}"));
        Self { path }
    }

    fn write(&self, rel: &str, content: &str) {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        }
        std::fs::write(full, content).unwrap_or_else(|e| panic!("write failed: {e}"));
    }

    fn open_workbench(&self) -> KodeWorkbench {
        KodeWorkbench::new(&self.path).unwrap_or_else(|e| panic!("workbench init failed: {e}"))
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn rust_provider() -> Arc<GrammarRegistry> {
    let registry = GrammarRegistry::new();
    for _ in 0..10_000 {
        match registry.hot_reload(LanguageDefinition::builtin(Language::Rust)) {
            Ok(_) => return Arc::new(registry),
            Err(GrammarError::CompilationConcurrencyLimit { .. }) => std::thread::yield_now(),
            Err(error) => panic!("rust grammar install failed: {error}"),
        }
    }
    panic!("rust grammar install did not complete");
}

fn rust_provider_ref(registry: &GrammarRegistry) -> Arc<dyn SyntaxProvider> {
    let language = Language::from_path("main.rs").unwrap_or(Language::Rust);
    match registry.get(language.id()) {
        Some(provider) => provider,
        None => panic!("rust grammar was not installed"),
    }
}

fn active_text(wb: &KodeWorkbench) -> String {
    wb.active_buffer()
        .unwrap_or_else(|| panic!("expected active buffer"))
        .read_text()
        .unwrap_or_else(|e| panic!("read_text failed: {e}"))
}

fn assert_matches_full_rebuild(wb: &KodeWorkbench, registry: &GrammarRegistry) {
    let text = active_text(wb);
    let provider = rust_provider_ref(registry);
    let provider = provider.as_ref();
    let expected_folding = FoldingMap::from_provider(provider, &text)
        .unwrap_or_else(|e| panic!("expected folding failed: {e}"));
    let actual_folding: Vec<(u64, u64, kode_editor::FoldKind)> = wb
        .editor_composition()
        .folding()
        .regions()
        .iter()
        .map(|region| (region.start_line(), region.end_line(), region.kind()))
        .collect();
    let expected_folding_ranges: Vec<(u64, u64, kode_editor::FoldKind)> = expected_folding
        .regions()
        .iter()
        .map(|region| (region.start_line(), region.end_line(), region.kind()))
        .collect();
    assert_eq!(
        actual_folding, expected_folding_ranges,
        "fold ranges diverged"
    );

    let expected_symbols = LocalSymbolIndex::build(provider, &text)
        .unwrap_or_else(|e| panic!("expected outline failed: {e}"));
    let actual_symbols: Vec<(String, SymbolKind, u64)> = wb
        .editor_composition()
        .symbols()
        .map(|symbols| {
            symbols
                .declarations()
                .iter()
                .map(|declaration| {
                    (
                        declaration.name().to_owned(),
                        declaration.kind(),
                        declaration.line(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let expected_symbol_rows: Vec<(String, SymbolKind, u64)> = expected_symbols
        .declarations()
        .iter()
        .map(|declaration| {
            (
                declaration.name().to_owned(),
                declaration.kind(),
                declaration.line(),
            )
        })
        .collect();
    assert_eq!(actual_symbols, expected_symbol_rows, "outline diverged");
}

fn random_boundary(buffer: &TextBuffer, next: &mut impl FnMut() -> u64) -> u64 {
    let len = buffer.len();
    if len == 0 {
        return 0;
    }
    let mut offset = next() % (len + 1);
    while offset > 0 && !buffer.is_boundary(ByteOffset(offset)).unwrap_or(false) {
        offset -= 1;
    }
    offset
}

#[test]
fn edit_delta_capture_handles_empty_crlf_eof_and_full_delete() {
    let mut buffer = TextBuffer::new("").unwrap_or_else(|e| panic!("{e}"));
    let start = crate::workbench_app::editor::EditDelta::capture_before(
        &buffer,
        ByteOffset(0),
        ByteOffset(0),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(0), "a\r\nb")
        .unwrap_or_else(|e| panic!("{e}"));
    let delta = crate::workbench_app::editor::EditDelta::finish(start, &buffer, 4)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(delta.old_start_line, 0);
    assert_eq!(delta.old_end_line, 1);
    assert_eq!(delta.inserted_lines, 2);
    assert_eq!(delta.new_total_lines, 2);
    assert_eq!(delta.old_start_byte, 0);
    assert_eq!(delta.old_end_byte, 0);
    assert_eq!(delta.new_end_byte, 4);

    let start = crate::workbench_app::editor::EditDelta::capture_before(
        &buffer,
        ByteOffset(0),
        ByteOffset(buffer.len()),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    buffer
        .apply_edit(ByteOffset(0), ByteOffset(4), "")
        .unwrap_or_else(|e| panic!("{e}"));
    let delta = crate::workbench_app::editor::EditDelta::finish(start, &buffer, 0)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(delta.old_start_line, 0);
    assert_eq!(delta.old_end_line, 2);
    assert_eq!(delta.inserted_lines, 1);
    assert_eq!(delta.new_total_lines, 1);
    assert_eq!(delta.inverted().inserted_lines, 2);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single regression walks 500 deterministic random edits and full-rebuild comparison"
)]
fn random_edits_and_undos_match_full_rebuild_after_deferred_analysis() {
    let ws = TempWorkspace::new("random");
    ws.write(
        "main.rs",
        "fn alpha() {\n    let x = 1;\n    if x > 0 {\n        let y = 2;\n    }\n}\nfn beta() {\n    let z = 3;\n}\n",
    );
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let registry = rust_provider();
    let doc_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("active document id missing"));

    let snippets = [
        "a",
        "x\ny",
        "\r\n",
        "fn z() {\n}",
        "\n",
        "}",
        "let q = 1;\n",
        "/*\n*/",
    ];
    let mut rng = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = || {
        rng = rng
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        rng
    };

    for step in 0..500_u32 {
        let action = next() % 10;
        match action {
            0..=3 => {
                let (start, snippet) = {
                    let buffer = wb
                        .active_buffer()
                        .unwrap_or_else(|| panic!("active buffer missing"));
                    let start = random_boundary(buffer, &mut next);
                    let snippet = snippets[(next() as usize) % snippets.len()];
                    (start, snippet)
                };
                wb.edit_active(ByteOffset(start), ByteOffset(start), snippet)
                    .unwrap_or_else(|e| panic!("insert failed at step {step}: {e}"));
            }
            4..=6 => {
                let (start, end) = {
                    let buffer = wb
                        .active_buffer()
                        .unwrap_or_else(|| panic!("active buffer missing"));
                    let first = random_boundary(buffer, &mut next);
                    let second = random_boundary(buffer, &mut next);
                    (first.min(second), first.max(second))
                };
                if start < end {
                    wb.edit_active(ByteOffset(start), ByteOffset(end), "")
                        .unwrap_or_else(|e| panic!("delete failed at step {step}: {e}"));
                }
            }
            7 => {
                let _ = wb.undo_active();
            }
            8 => {
                let _ = wb.redo_active();
            }
            _ => {
                let anchors: Vec<u64> = wb
                    .editor_composition()
                    .folding()
                    .regions()
                    .iter()
                    .map(|region| region.start_line())
                    .collect();
                if !anchors.is_empty() {
                    let anchor = anchors[(next() as usize) % anchors.len()];
                    let _ = wb.toggle_fold(anchor);
                }
            }
        }
        if step % 53 == 0 {
            let _ = wb.flush_deferred_analysis();
        }
    }

    wb.request_analysis(doc_id);
    assert!(wb.flush_deferred_analysis());
    assert!(!wb.editor_composition().analysis_stale());
    assert_matches_full_rebuild(&wb, &registry);
}

#[test]
fn crlf_and_fold_boundary_deletes_match_full_rebuild_after_deferred_analysis() {
    let ws = TempWorkspace::new("crlf");
    ws.write(
        "main.rs",
        "fn alpha() {\r\n    let x = 1;\r\n}\r\nfn beta() {\r\n    let z = 3;\r\n}\r\n",
    );
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let registry = rust_provider();
    let doc_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("active document id missing"));

    // Delete across the alpha fold closing boundary and into beta.
    wb.edit_active(ByteOffset(14), ByteOffset(38), "")
        .unwrap_or_else(|e| panic!("spanning delete failed: {e}"));
    wb.edit_active(ByteOffset(0), ByteOffset(0), "\r\nfn gamma() {\r\n}\r\n")
        .unwrap_or_else(|e| panic!("crlf insert failed: {e}"));
    wb.request_analysis(doc_id);
    assert!(wb.flush_deferred_analysis());
    assert_matches_full_rebuild(&wb, &registry);

    // Delete the whole document, then insert a fresh declaration at EOF.
    let len = wb.active_buffer().map_or(0, |buffer| buffer.len());
    wb.edit_active(ByteOffset(0), ByteOffset(len), "")
        .unwrap_or_else(|e| panic!("full delete failed: {e}"));
    wb.request_analysis(doc_id);
    assert!(wb.flush_deferred_analysis());
    assert_matches_full_rebuild(&wb, &registry);
    wb.edit_active(ByteOffset(0), ByteOffset(0), "fn empty() {\n}\n")
        .unwrap_or_else(|e| panic!("empty insert failed: {e}"));
    wb.request_analysis(doc_id);
    assert!(wb.flush_deferred_analysis());
    assert_matches_full_rebuild(&wb, &registry);
}

#[test]
fn multi_edit_transaction_shifts_outline_once() {
    let ws = TempWorkspace::new("multi");
    ws.write(
        "main.rs",
        "fn alpha() {\n    foo();\n}\nfn beta() {\n    foo();\n}\n",
    );
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let registry = rust_provider();
    let doc_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("active document id missing"));
    let rev = wb
        .active_buffer()
        .unwrap_or_else(|| panic!("buffer missing"))
        .revision()
        .raw();
    let count = wb
        .replace_all_atomic("foo", "bar\nbaz", FindOptions::default(), rev)
        .unwrap_or_else(|e| panic!("replace all failed: {e}"));
    assert_eq!(count, 2);

    // Before deferred rebuild, beta must shift exactly one line (line 3 -> line 4).
    let declarations: Vec<(String, u64)> = wb
        .editor_composition()
        .symbols()
        .map(|symbols| {
            symbols
                .declarations()
                .iter()
                .map(|declaration| (declaration.name().to_owned(), declaration.line()))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        declarations,
        vec![("alpha".to_owned(), 0), ("beta".to_owned(), 4)]
    );
    assert!(
        wb.editor_composition()
            .folding()
            .regions()
            .iter()
            .any(|region| region.start_line() == 4),
        "beta fold must start at shifted line 4"
    );

    wb.request_analysis(doc_id);
    assert!(wb.flush_deferred_analysis());
    assert_matches_full_rebuild(&wb, &registry);

    // Undo the multi-edit transaction and confirm the projection returns to line 3.
    assert_eq!(wb.undo_active(), Ok(true));
    assert_eq!(
        wb.editor_composition()
            .symbols()
            .map(|symbols| symbols.declarations().last().map(|decl| decl.line())),
        Some(Some(3))
    );
    wb.request_analysis(doc_id);
    assert!(wb.flush_deferred_analysis());
    assert_matches_full_rebuild(&wb, &registry);
}

#[test]
fn typing_one_character_reads_full_buffer_zero_times() {
    for (label, repeats) in [("500", 167_usize), ("5000", 1667), ("20000", 6667)] {
        let ws = TempWorkspace::new(&format!("typing-{label}"));
        let mut content = String::new();
        for index in 0..repeats {
            content.push_str(&format!("fn f{index}() {{\n    let x = {index};\n}}\n"));
        }
        ws.write("main.rs", &content);
        let mut wb = ws.open_workbench();
        wb.open_file("main.rs")
            .unwrap_or_else(|e| panic!("open failed: {e}"));
        wb.place_cursor_at_byte(0, false);

        read_audit::reset();
        let revision_before = wb
            .active_buffer()
            .unwrap_or_else(|| panic!("buffer missing"))
            .revision()
            .raw();
        wb.insert_char_with_pairs('x', false)
            .unwrap_or_else(|e| panic!("typing failed: {e}"));
        assert_eq!(
            read_audit::count(),
            0,
            "typing on {label}-line document must not call read_text"
        );
        assert!(
            wb.active_buffer()
                .unwrap_or_else(|| panic!("buffer missing"))
                .revision()
                .raw()
                > revision_before
        );
        assert!(wb.editor_composition().analysis_stale());

        read_audit::reset();
        assert!(wb.flush_deferred_analysis());
        assert!(
            read_audit::count() >= 1,
            "deferred analysis must read the buffer once"
        );
        assert!(!wb.editor_composition().analysis_stale());
    }
}

#[test]
fn request_analysis_timer_resets_on_new_edits() {
    let mut composition =
        crate::workbench_app::editor::EditorComposition::new().unwrap_or_else(|e| panic!("{e}"));
    let doc_id = DocumentId::new(7);
    let t0 = Instant::now();
    composition.schedule_analysis(doc_id, t0, Duration::from_millis(120));
    assert_eq!(
        composition.take_due_analysis(t0 + Duration::from_millis(100)),
        None
    );
    composition.schedule_analysis(
        doc_id,
        t0 + Duration::from_millis(100),
        Duration::from_millis(120),
    );
    assert_eq!(
        composition.take_due_analysis(t0 + Duration::from_millis(150)),
        None
    );
    assert_eq!(
        composition.take_due_analysis(t0 + Duration::from_millis(220)),
        Some(doc_id)
    );
}
