// @author kongweiguang
#![deny(unsafe_code)]

//! A2 controller integration tests: stale generation rejection, panic degradation, bounded
//! close/switch/drop, oversized skip, and wake-driven analysis publication.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_buffer::ByteOffset;

use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::editor::MAX_ANALYSIS_SNAPSHOT_BYTES;
use crate::workbench_app::editor::read_audit;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-a2-{label}-{}-{seq}", std::process::id()));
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

fn active_text(wb: &KodeWorkbench) -> String {
    wb.active_buffer()
        .unwrap_or_else(|| panic!("expected active buffer"))
        .read_text()
        .unwrap_or_else(|e| panic!("read_text failed: {e}"))
}

fn active_document_id(wb: &KodeWorkbench) -> kode_core::services::DocumentId {
    wb.registry
        .active_document_id()
        .unwrap_or_else(|| panic!("active document id missing"))
}

fn wait_for_initial_folds(wb: &mut KodeWorkbench, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let _ = wb.poll_deferred_analysis(Instant::now());
        if !wb.editor_composition().folding().regions().is_empty() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "initial open analysis must publish folds"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn wait_for_initial_outline(wb: &mut KodeWorkbench, name: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let _ = wb.poll_deferred_analysis(Instant::now());
        let found = wb.editor_composition().symbols().is_some_and(|symbols| {
            symbols
                .declarations()
                .iter()
                .any(|declaration| declaration.name() == name)
        });
        if found {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "initial open analysis must publish outline {name}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn reload_same_revision_with_old_content_generation_is_discarded() {
    let ws = TempWorkspace::new("gen-guard");
    ws.write("main.rs", "fn current() {\n    let x = 1;\n}\n");
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    let doc_id = active_document_id(&wb);
    let (document_revision, content_generation) = {
        let buffer = wb
            .active_buffer()
            .unwrap_or_else(|| panic!("buffer missing"));
        (buffer.revision().raw(), buffer.source_generation().raw())
    };
    let grammar_generation = wb.editor_composition().grammar_generation();
    wait_for_initial_folds(&mut wb, Duration::from_secs(3));
    let current_regions = wb.editor_composition().folding().regions().len();
    assert!(current_regions > 0, "initial open must publish folds");

    let old_source =
        "fn stale_name() {\n    let y = 2;\n    if y > 0 {\n        let z = 3;\n    }\n}\n";
    assert!(
        wb.editor_composition_mut()
            .submit_synthetic_analysis_for_test(
                doc_id,
                document_revision,
                content_generation.wrapping_add(1),
                grammar_generation,
                old_source,
            )
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while wb.editor_composition().has_pending_analysis() {
        assert!(
            Instant::now() < deadline,
            "stale synthetic job must be consumed"
        );
        let _ = wb.poll_deferred_analysis(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
    let names: Vec<String> = wb
        .editor_composition()
        .symbols()
        .map(|symbols| {
            symbols
                .declarations()
                .iter()
                .map(|declaration| declaration.name().to_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(names.iter().any(|name| name == "current"));
    assert!(!names.iter().any(|name| name == "stale_name"));
    assert_eq!(
        wb.editor_composition().folding().regions().len(),
        current_regions
    );
}

#[test]
fn worker_panic_records_one_error_and_degrades_without_blocking_editing() {
    let ws = TempWorkspace::new("panic-degrade");
    ws.write("main.rs", "fn alpha() {\n    let x = 1;\n}\n");
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    wait_for_initial_folds(&mut wb, Duration::from_secs(3));
    assert!(!wb.editor_composition().folding().regions().is_empty());
    assert!(wb.inject_analysis_panic_for_test());
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut error_count = 0_usize;
    while Instant::now() < deadline {
        let _ = wb.poll_deferred_analysis(Instant::now());
        error_count = wb
            .service_errors
            .iter()
            .filter(|error| error.contains("stopped unexpectedly"))
            .count();
        if error_count > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(error_count, 1, "worker panic must record one service error");
    assert!(wb.editor_composition().folding().regions().is_empty());
    assert!(wb.editor_composition().symbols().is_none());

    wb.edit_active(ByteOffset(0), ByteOffset(0), "// edit\n")
        .unwrap_or_else(|e| panic!("edit after panic failed: {e}"));
    let text = active_text(&wb);
    assert!(text.starts_with("// edit\n"));
    let _ = wb.poll_deferred_analysis(Instant::now());
    assert_eq!(
        wb.service_errors
            .iter()
            .filter(|error| error.contains("stopped unexpectedly"))
            .count(),
        1,
        "editing after panic must not spam additional errors"
    );
}

#[test]
fn rapid_typing_keeps_zero_ui_reads_and_single_pending_job() {
    let ws = TempWorkspace::new("rapid-typing");
    let mut content = String::new();
    for index in 0..500 {
        content.push_str(&format!("fn f{index}() {{\n    let x = {index};\n}}\n"));
    }
    ws.write("main.rs", &content);
    let mut wb = ws.open_workbench();
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open failed: {e}"));
    wb.place_cursor_at_byte(0, false);
    read_audit::reset();
    for index in 0..100 {
        wb.edit_active(ByteOffset(0), ByteOffset(0), "x")
            .unwrap_or_else(|e| panic!("edit {index} failed: {e}"));
    }
    assert_eq!(
        read_audit::count(),
        0,
        "typing must not materialize full text"
    );
    assert!(wb.editor_composition().analysis_stale());
    assert!(wb.flush_deferred_analysis());
    assert_eq!(read_audit::count(), 0, "publishing must stay off UI reads");
    assert!(!wb.editor_composition().analysis_stale());
}

#[test]
fn project_switch_and_drop_shutdown_bounded_with_background_work() {
    let ws1 = TempWorkspace::new("switch-a");
    let ws2 = TempWorkspace::new("switch-b");
    let big = "fn big() {\n    let value = 1;\n}\n".repeat(4000);
    ws1.write("main.rs", "fn main() {}\n");
    ws1.write("big.rs", &big);
    ws2.write("main.rs", "fn other() {}\n");
    let mut wb = ws1.open_workbench();
    wb.open_file("big.rs")
        .unwrap_or_else(|e| panic!("open big failed: {e}"));
    assert!(wb.registry.active_document_id().is_some());
    let started = Instant::now();
    wb.switch_workspace_root(&ws2.path)
        .unwrap_or_else(|e| panic!("switch workspace failed: {e}"));
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "workspace switch with running analysis must stay bounded"
    );
    let expected = std::fs::canonicalize(&ws2.path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(PathBuf::from(wb.workspace_root_str()), expected);
    let drop_started = Instant::now();
    drop(wb);
    assert!(
        drop_started.elapsed() < Duration::from_secs(3),
        "dropping a workbench with analysis work must stay bounded"
    );
}

#[test]
fn closing_document_with_background_analysis_cancels_worker_work() {
    let ws = TempWorkspace::new("close-doc");
    ws.write("main.rs", "fn main() {}\n");
    let big = "fn closing() {\n    let value = 1;\n}\n".repeat(3000);
    ws.write("big.rs", &big);
    let mut wb = ws.open_workbench();
    wb.open_file("big.rs")
        .unwrap_or_else(|e| panic!("open big failed: {e}"));
    let view_id = wb
        .registry
        .active_view()
        .unwrap_or_else(|| panic!("active view missing"));
    wb.close_view(view_id)
        .unwrap_or_else(|e| panic!("close view failed: {e}"));
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let _ = wb.poll_deferred_analysis(Instant::now());
        if !wb.editor_composition().has_pending_analysis() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "closed document analysis must drain"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(wb.oldest_service_error().is_none());
    wb.open_file("main.rs")
        .unwrap_or_else(|e| panic!("open main failed: {e}"));
    assert!(active_text(&wb).contains("fn main"));
    wait_for_initial_outline(&mut wb, "main", Duration::from_secs(3));
    assert!(
        wb.editor_composition()
            .symbols()
            .is_some_and(|symbols| symbols
                .declarations()
                .iter()
                .any(|declaration| declaration.name() == "main")),
        "opening another document after close must publish its outline"
    );
}

#[test]
fn oversized_document_skips_analysis_without_clearing_text_or_spamming_errors() {
    let ws = TempWorkspace::new("oversized");
    let content =
        "fn huge() {\n    let x = 1;\n}\n".repeat(MAX_ANALYSIS_SNAPSHOT_BYTES as usize / 28 + 2000);
    ws.write("huge.rs", &content);
    let mut wb = ws.open_workbench();
    wb.open_file("huge.rs")
        .unwrap_or_else(|e| panic!("open huge failed: {e}"));
    assert_eq!(active_text(&wb), content);
    assert!(wb.editor_composition().folding().regions().is_empty());
    assert!(wb.editor_composition().symbols().is_none());
    let doc_id = active_document_id(&wb);
    wb.request_analysis(doc_id);
    let _ = wb.poll_deferred_analysis(Instant::now());
    assert!(wb.oldest_service_error().is_none());
    wb.edit_active(ByteOffset(0), ByteOffset(0), "// ok\n")
        .unwrap_or_else(|e| panic!("edit oversized failed: {e}"));
    assert!(active_text(&wb).starts_with("// ok\n"));
    let _ = wb.poll_deferred_analysis(Instant::now());
    assert!(wb.oldest_service_error().is_none());
}

#[test]
fn analysis_completion_notifies_wake_and_requests_redraw() {
    let ws = TempWorkspace::new("analysis-wake");
    let big = "fn generated() {\n    let x = 1;\n}\n".repeat(3000);
    ws.write("big.rs", &big);
    let mut wb = ws.open_workbench();
    let wake = AsyncWakeHandle::default();
    wb.set_wake_handle(wake.clone());
    wb.open_file("big.rs")
        .unwrap_or_else(|e| panic!("open big failed: {e}"));
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut woke = false;
    let mut published_redraw = false;
    while Instant::now() < deadline {
        if wake.take() {
            woke = true;
        }
        let changed = wb.poll_async_services();
        let has_folds = !wb.editor_composition().folding().regions().is_empty();
        if changed && has_folds {
            published_redraw = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(woke, "analysis completion must notify the wake handle");
    assert!(
        published_redraw,
        "published analysis must request redraw through async service polling"
    );
}

#[test]
fn source_guard_controller_never_calls_synchronous_editor_refresh() {
    fn collect_production_sources(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_production_sources(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                if name == "tests.rs" || name.ends_with("_tests.rs") || name.contains("tests") {
                    continue;
                }
                out.push(path);
            }
        }
    }

    let controller_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("workbench_app")
        .join("controller");
    let mut sources = Vec::new();
    collect_production_sources(&controller_dir, &mut sources);
    sources.push(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("workbench_app")
            .join("controller.rs"),
    );
    let mut offenders = Vec::new();
    for path in sources {
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        if content.contains("editor.refresh(") {
            offenders.push(path);
        }
    }
    assert!(
        offenders.is_empty(),
        "controller must not call synchronous editor refresh: {offenders:?}"
    );
    let editor_source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("workbench_app")
            .join("editor.rs"),
    )
    .unwrap_or_default();
    assert!(
        !editor_source.contains("fn refresh("),
        "EditorComposition must not expose a synchronous refresh method"
    );
}
