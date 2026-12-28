// @author kongweiguang
#![deny(unsafe_code)]

//! A3 behavior tests for every editing entry point routed through background analysis.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_buffer::ByteOffset;
use kode_core::services::{DocumentId, ResourceKey, ViewId};

use crate::search_panel::replace::ReplaceMatchSpan;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::chrome_layout::W10State;
use crate::workbench_app::shell_state::ShellState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

/// Isolated temporary workspace with deterministic cleanup.
pub(super) struct TempWorkspace {
    pub(super) path: PathBuf,
}

impl TempWorkspace {
    pub(super) fn new(label: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "kode-a3-{label}-{}-{seq}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("mkdir failed: {error}"));
        Self { path }
    }

    pub(super) fn write(&self, rel: &str, content: &str) {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|error| panic!("mkdir failed: {error}"));
        }
        fs::write(full, content).unwrap_or_else(|error| panic!("write failed: {error}"));
    }

    pub(super) fn open_workbench(&self) -> KodeWorkbench {
        KodeWorkbench::new_skeleton(&self.path)
            .unwrap_or_else(|error| panic!("workbench init failed: {error}"))
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(super) fn active_text(wb: &KodeWorkbench) -> String {
    wb.active_buffer()
        .unwrap_or_else(|| panic!("expected active buffer"))
        .read_text()
        .unwrap_or_else(|error| panic!("read_text failed: {error}"))
}

pub(super) fn wait_idle(wb: &mut KodeWorkbench, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let _ = wb.flush_deferred_analysis();
        let _ = wb.poll_deferred_analysis(Instant::now());
        if !wb.editor_composition().has_pending_analysis()
            && !wb.editor_composition().analysis_stale()
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "background analysis did not settle"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub(super) fn outline_names(wb: &KodeWorkbench) -> Vec<String> {
    wb.editor_composition()
        .symbols()
        .map(|symbols| {
            symbols
                .declarations()
                .iter()
                .map(|declaration| declaration.name().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn outline_lines(wb: &KodeWorkbench) -> Vec<(String, u64)> {
    wb.editor_composition()
        .symbols()
        .map(|symbols| {
            symbols
                .declarations()
                .iter()
                .map(|declaration| (declaration.name().to_owned(), declaration.line()))
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn fold_ranges(wb: &KodeWorkbench) -> Vec<(u64, u64)> {
    wb.editor_composition()
        .folding()
        .regions()
        .iter()
        .map(|region| (region.start_line(), region.end_line()))
        .collect()
}

pub(super) fn fold_anchors(wb: &KodeWorkbench) -> Vec<u64> {
    wb.editor_composition()
        .folding()
        .collapsed_anchor_lines()
        .into_iter()
        .collect()
}

pub(super) fn assert_lsp_consistent(wb: &KodeWorkbench) {
    let buffer = wb
        .active_buffer()
        .unwrap_or_else(|| panic!("expected active buffer for LSP"));
    let stamp = wb
        .active_stamp()
        .unwrap_or_else(|| panic!("expected active LSP stamp"));
    let core = stamp.core_stamp();
    assert_eq!(stamp.revision, buffer.revision().raw());
    assert_eq!(core.source_generation, buffer.source_generation().raw());
    assert_eq!(
        core.provider_generation,
        wb.editor_composition().grammar_generation()
    );
    wb.validate_stamp(stamp)
        .unwrap_or_else(|error| panic!("LSP stamp validation failed: {error}"));
}

pub(super) fn document_for_path(wb: &KodeWorkbench, ws: &TempWorkspace, rel: &str) -> DocumentId {
    let canonical =
        fs::canonicalize(ws.path.join(rel)).unwrap_or_else(|error| panic!("canonicalize: {error}"));
    wb.registry
        .document_for_key(&ResourceKey::File(canonical))
        .unwrap_or_else(|| panic!("document missing for {rel}"))
        .document_id()
}

pub(super) fn first_view_for(wb: &KodeWorkbench, document_id: DocumentId) -> ViewId {
    wb.registry
        .views_for_document(document_id)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("view missing for {document_id:?}"))
}

pub(super) fn spans_for(text: &str, needle: &str) -> Vec<ReplaceMatchSpan> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(relative) = text[from..].find(needle) {
        let start = from + relative;
        let end = start + needle.len();
        spans.push(ReplaceMatchSpan {
            start_byte: start,
            end_byte: end,
            expected_text: needle.to_owned(),
        });
        from = end;
    }
    spans
}

#[test]
fn initial_document_and_open_route_through_background_analysis() {
    let ws = TempWorkspace::new("initial");
    ws.write("main.rs", "fn main() {\n    let x = 1;\n}\n");
    let mut wb = ws.open_workbench();
    assert!(
        !wb.editor_composition().has_pending_analysis(),
        "welcome document must not queue editor analysis"
    );
    wb.open_file("main.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    assert_eq!(active_text(&wb), "fn main() {\n    let x = 1;\n}\n");
    assert_eq!(outline_names(&wb), vec!["main".to_owned()]);
    assert!(fold_ranges(&wb).iter().any(|(start, _)| *start == 0));
    assert_lsp_consistent(&wb);
}

#[test]
fn open_and_switch_reuse_cached_analysis_without_resubmission() {
    let ws = TempWorkspace::new("switch");
    ws.write("alpha.rs", "fn alpha() {\n    let a = 1;\n}\n");
    ws.write("beta.rs", "fn beta() {\n    let b = 2;\n}\n");
    let mut wb = ws.open_workbench();
    wb.open_file("alpha.rs")
        .unwrap_or_else(|error| panic!("open alpha failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let alpha_doc = document_for_path(&wb, &ws, "alpha.rs");
    let alpha_view = first_view_for(&wb, alpha_doc);
    let alpha_ranges = fold_ranges(&wb);
    let alpha_outline = outline_names(&wb);
    assert!(!alpha_ranges.is_empty());
    wb.open_file("beta.rs")
        .unwrap_or_else(|error| panic!("open beta failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let cached_before = wb.editor_composition().cached_analysis_document_count();
    wb.activate_view(alpha_view)
        .unwrap_or_else(|error| panic!("activate alpha failed: {error}"));
    assert!(
        !wb.editor_composition().has_pending_analysis(),
        "switching to a cached tab must not submit analysis"
    );
    assert_eq!(
        wb.editor_composition().cached_analysis_document_count(),
        cached_before
    );
    assert_eq!(fold_ranges(&wb), alpha_ranges);
    assert_eq!(outline_names(&wb), alpha_outline);
    assert_eq!(active_text(&wb), "fn alpha() {\n    let a = 1;\n}\n");
    assert_lsp_consistent(&wb);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single flow checks typing, undo, redo, single replace, and replace all projections"
)]
fn typing_undo_redo_and_file_replace_keep_all_projections_consistent() {
    let ws = TempWorkspace::new("delta-ops");
    let source = "fn alpha() {\n    let foo = 1;\n}\nfn beta() {\n    let foo = 2;\n}\n";
    ws.write("main.rs", source);
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let initial_revision = wb
        .active_buffer()
        .unwrap_or_else(|| panic!("buffer missing"))
        .revision()
        .raw();

    wb.edit_active(ByteOffset(0), ByteOffset(0), "// hi\n")
        .unwrap_or_else(|error| panic!("typing failed: {error}"));
    assert!(wb.editor_composition().analysis_stale());
    wait_idle(&mut wb, Duration::from_secs(5));
    assert!(active_text(&wb).starts_with("// hi\n"));
    assert_eq!(
        outline_lines(&wb),
        vec![("alpha".to_owned(), 1), ("beta".to_owned(), 4),]
    );
    let shifted_ranges = fold_ranges(&wb);
    assert!(shifted_ranges.iter().any(|(start, _)| *start == 1));
    assert!(shifted_ranges.iter().any(|(start, _)| *start == 4));
    assert_ne!(
        wb.active_buffer()
            .unwrap_or_else(|| panic!("buffer missing"))
            .revision()
            .raw(),
        initial_revision
    );
    assert_lsp_consistent(&wb);

    assert_eq!(wb.undo_active(), Ok(true));
    wait_idle(&mut wb, Duration::from_secs(5));
    assert_eq!(active_text(&wb), source);
    assert_eq!(
        outline_lines(&wb),
        vec![("alpha".to_owned(), 0), ("beta".to_owned(), 3),]
    );
    assert!(fold_ranges(&wb).iter().any(|(start, _)| *start == 0));
    assert_lsp_consistent(&wb);

    assert_eq!(wb.redo_active(), Ok(true));
    wait_idle(&mut wb, Duration::from_secs(5));
    assert!(active_text(&wb).starts_with("// hi\n"));
    assert_eq!(
        outline_lines(&wb),
        vec![("alpha".to_owned(), 1), ("beta".to_owned(), 4),]
    );
    assert_lsp_consistent(&wb);

    let text = active_text(&wb);
    let match_start = text
        .find("foo")
        .unwrap_or_else(|| panic!("foo missing after redo")) as u64;
    wb.select_byte_range(match_start, match_start + 3);
    let revision = wb
        .active_buffer()
        .unwrap_or_else(|| panic!("buffer missing"))
        .revision()
        .raw();
    assert!(
        wb.replace_current_match_with_flags("foo", "qux", 0, revision)
            .unwrap_or_else(|error| panic!("single replace failed: {error}"))
    );
    wait_idle(&mut wb, Duration::from_secs(5));
    assert!(active_text(&wb).contains("let qux = 1;"));
    assert_lsp_consistent(&wb);

    let revision = wb
        .active_buffer()
        .unwrap_or_else(|| panic!("buffer missing"))
        .revision()
        .raw();
    assert_eq!(
        wb.replace_all_atomic_with_flags("foo", "bar\nbaz", 0, revision)
            .unwrap_or_else(|error| panic!("replace all failed: {error}")),
        1
    );
    assert!(wb.editor_composition().analysis_stale());
    wait_idle(&mut wb, Duration::from_secs(5));
    assert!(active_text(&wb).contains("bar\nbaz"));
    assert_eq!(
        outline_lines(&wb),
        vec![("alpha".to_owned(), 1), ("beta".to_owned(), 4),]
    );
    assert!(fold_ranges(&wb).iter().any(|(start, _)| *start == 4));
    assert_lsp_consistent(&wb);
}

#[test]
fn external_reload_and_append_replace_document_and_discard_stale_results() {
    let ws = TempWorkspace::new("reload");
    ws.write("main.rs", "fn old_name() {\n    let x = 1;\n}\n");
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let document_id = wb
        .registry
        .active_document_id()
        .unwrap_or_else(|| panic!("active document missing"));
    let (old_revision, old_generation) = {
        let buffer = wb
            .active_buffer()
            .unwrap_or_else(|| panic!("buffer missing"));
        (buffer.revision().raw(), buffer.source_generation().raw())
    };
    let grammar_generation = wb.editor_composition().grammar_generation();
    let replacement =
        "fn new_name() {\n    let y = 2;\n    if y > 0 {\n        let z = y;\n    }\n}\n";
    ws.write("main.rs", replacement);
    assert!(wb.poll_active_external_reload());
    assert!(
        wb.editor_composition_mut()
            .submit_synthetic_analysis_for_test(
                document_id,
                old_revision,
                old_generation,
                grammar_generation,
                "fn stale_name() {\n    let stale = 1;\n}\n",
            ),
        "synthetic stale job must be accepted by the worker"
    );
    wait_idle(&mut wb, Duration::from_secs(5));
    assert_eq!(active_text(&wb), replacement);
    assert_eq!(outline_names(&wb), vec!["new_name".to_owned()]);
    assert!(!outline_names(&wb).iter().any(|name| name == "stale_name"));
    assert!(fold_ranges(&wb).iter().any(|(start, _)| *start == 0));
    assert!(!fold_ranges(&wb).iter().any(|(start, _)| *start == 1));
    assert_ne!(
        wb.active_buffer()
            .unwrap_or_else(|| panic!("buffer missing"))
            .revision()
            .raw(),
        old_revision
    );
    assert_lsp_consistent(&wb);

    let appended = format!("{replacement}\nfn tail() {{\n    let t = 3;\n}}\n");
    ws.write("main.rs", &appended);
    assert!(wb.poll_active_external_reload());
    wait_idle(&mut wb, Duration::from_secs(5));
    assert_eq!(active_text(&wb), appended);
    assert_eq!(
        outline_names(&wb),
        vec!["new_name".to_owned(), "tail".to_owned()]
    );
    let tail_line = outline_lines(&wb)
        .into_iter()
        .find(|(name, _)| name == "tail")
        .map(|(_, line)| line)
        .unwrap_or_else(|| panic!("tail outline missing"));
    assert!(
        fold_ranges(&wb)
            .iter()
            .any(|(start, _)| *start == tail_line)
    );
    assert_lsp_consistent(&wb);
}

#[test]
fn draft_recovery_replaces_document_and_updates_analysis() {
    let ws = TempWorkspace::new("draft-ws");
    let store = TempWorkspace::new("draft-store");
    ws.write("notes.rs", "fn original() {\n    let x = 1;\n}\n");
    let draft = "fn restored() {\n    let y = 2;\n    if y > 0 {\n        let z = y;\n    }\n}\n";
    let shell = ShellState::default();
    let w10 = W10State::default();
    let mut wb = ws.open_workbench();
    wb.open_file("notes.rs")
        .unwrap_or_else(|error| panic!("open failed: {error}"));
    wait_idle(&mut wb, Duration::from_secs(5));
    let len = wb.active_buffer().map_or(0, |buffer| buffer.len());
    wb.edit_active(ByteOffset(0), ByteOffset(len), draft)
        .unwrap_or_else(|error| panic!("draft edit failed: {error}"));
    wb.save_session_to_dir(&store.path, &shell, &w10)
        .unwrap_or_else(|error| panic!("save session failed: {error}"));

    let mut restored = KodeWorkbench::new_skeleton(&ws.path)
        .unwrap_or_else(|error| panic!("restored init failed: {error}"));
    let mut shell2 = ShellState::default();
    let mut w10_2 = W10State::default();
    assert!(restored.restore_session_from_dir(&store.path, &mut shell2, &mut w10_2));
    wait_idle(&mut restored, Duration::from_secs(5));
    assert_eq!(active_text(&restored), draft);
    assert_eq!(outline_names(&restored), vec!["restored".to_owned()]);
    assert!(fold_ranges(&restored).iter().any(|(start, _)| *start == 0));
    assert!(
        restored
            .active_buffer()
            .is_some_and(kode_buffer::TextBuffer::is_dirty)
    );
    assert_lsp_consistent(&restored);
}
