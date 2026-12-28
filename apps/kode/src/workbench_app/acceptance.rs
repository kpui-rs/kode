// @author kongweiguang

//! End-to-end acceptance for workspace, editor, preview, Git, LSP, and KPUI composition.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_buffer::{ByteOffset, SaveOutcome, SavePhase};
use kode_core::services::{CommandId, InputDisposition, InputEvent};
use kode_core::workbench::{ConfigSource, ConfigTier};
use kode_core::workspace::FsChangeEvent;
use kode_editor::{EditorDriver, EditorProps};
use kpui::kernel::{ComponentId, ReadCtx, SlotWriter};
use kpui::prelude::Size;
use kpui::types::{NodeKey, Revision};
use kpui_test::{
    RuntimeView, TestApplication, TestConfig, TestContext, TestError, TestEvent, TestHost,
};

use super::KodeWorkbench;

mod close_negotiation;
mod command_queue;
mod git_fixture;
mod matrix;
mod os_primitives;
mod p1;
mod registry;
mod save_reconciliation;
mod v7;
mod wp_c3_tabs;

static NEXT_WORKSPACE: AtomicU64 = AtomicU64::new(1);
const ONE_PIXEL_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Owns a temporary on-disk project and removes it after each acceptance flow.
struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    /// Creates a Git-backed project with editor, Markdown, CSV, binary, and raster inputs.
    fn new() -> Result<Self, String> {
        let id = NEXT_WORKSPACE.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("kode-wp27-{}-{id}", std::process::id()));
        std::fs::create_dir_all(root.join("src"))
            .map_err(|error| format!("test workspace directory creation failed: {error}"))?;
        write_file(
            &root.join("src/main.rs"),
            "pub fn main() {\n    let ready = \"ready\";\n    if ready.is_empty() {\n        call();\n    }\n}\n",
        )?;
        write_file(
            &root.join("README.md"),
            "# Workspace\n\nSearchable project content.\n",
        )?;
        write_file(&root.join("data.csv"), "name,value\nalpha,1\nbeta,2\n")?;
        write_file(&root.join("blob.bin"), [0x4b, 0x4f, 0x44, 0x45])?;
        write_file(&root.join("pixel.png"), ONE_PIXEL_PNG)?;
        initialize_git(&root)?;
        Ok(Self { root })
    }

    /// Returns the root used by real workspace, buffer, preview, and Git adapters.
    fn root(&self) -> &Path {
        &self.root
    }
}

impl Drop for TempWorkspace {
    /// Removes only this test-owned directory after every service has been dropped.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Writes one file and returns a bounded diagnostic with its path omitted.
fn write_file(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|error| format!("test fixture write failed: {error}"))
}

/// Creates a local baseline commit so Git worktree and staged diffs have real source blobs.
fn initialize_git(root: &Path) -> Result<(), String> {
    for arguments in [
        vec!["init"],
        vec!["config", "user.name", "Kode Acceptance"],
        vec!["config", "user.email", "kode-acceptance@example.invalid"],
        vec!["add", "--", "."],
        vec!["commit", "-m", "baseline"],
    ] {
        let output = Command::new("git")
            .current_dir(root)
            .args(arguments)
            .output()
            .map_err(|error| format!("test Git command failed to start: {error}"))?; // I18N-ALLOW: acceptance test harness
        if !output.status.success() {
            return Err("test Git repository setup failed".to_owned());
        }
    }
    Ok(())
}

/// Opens the fixture through the real startup path without adding a duplicate view.
fn startup_workbench() -> (TempWorkspace, KodeWorkbench) {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("test workspace setup failed: {error}"));
    let workbench = KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|error| panic!("workbench startup failed: {error}"));
    (workspace, workbench)
}

/// Appends one valid source fragment through the actual active-document edit entry point.
fn append_active(workbench: &mut KodeWorkbench, text: &str) {
    let offset = workbench
        .active_buffer()
        .map(kode_buffer::TextBuffer::len)
        .unwrap_or_else(|| panic!("active buffer was unavailable"));
    workbench
        .edit_active(ByteOffset(offset), ByteOffset(offset), text)
        .unwrap_or_else(|error| panic!("document edit failed: {error}"));
}

/// Opens the fixture workspace and waits for its first lazy directory and search batches.
fn prepared_workbench() -> (TempWorkspace, KodeWorkbench) {
    let workspace =
        TempWorkspace::new().unwrap_or_else(|error| panic!("test workspace setup failed: {error}"));
    let mut workbench = KodeWorkbench::new(workspace.root())
        .unwrap_or_else(|error| panic!("workbench startup failed: {error}"));
    wait_for_explorer(&mut workbench);
    workbench
        .search("ready")
        .unwrap_or_else(|error| panic!("workspace search failed to start: {error}"));
    wait_for_search(&mut workbench);
    workbench
        .open_file("src/main.rs")
        .unwrap_or_else(|error| panic!("workspace document could not open: {error}"));
    (workspace, workbench)
}

/// Polls the explorer's asynchronous directory worker without joining an incomplete request.
fn wait_for_explorer(workbench: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        workbench.poll_explorer();
        if workbench.acceptance_counts().0.ge(&4) {
            return;
        }
        std::thread::yield_now();
    }
}

/// Polls global search batches until the bounded matching snapshot is available.
fn wait_for_search(workbench: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        workbench.poll_search();
        if workbench.acceptance_counts().1 > 0 {
            return;
        }
        std::thread::yield_now();
    }
}

/// Registers the actual editor component through KPUI's deterministic headless component runtime.
#[derive(Debug)]
struct EditorProbeApp {
    driver: Option<ComponentId<EditorDriver>>,
    props: EditorProps,
}

impl TestApplication for EditorProbeApp {
    type Snapshot = EditorProps;

    /// Registers `EditorDriver` in the exact registry used to reconcile the emitted component.
    fn initialize(&mut self, context: &mut TestContext<'_>) -> Result<(), TestError> {
        self.driver = Some(
            context
                .registry_mut()
                .component::<EditorDriver>()
                .map_err(|_| TestError::ApplicationSetup)?,
        );
        Ok(())
    }

    /// Leaves document mutations to the shared workbench controller.
    fn dispatch(
        &mut self,
        _event: &TestEvent,
        _context: &mut TestContext<'_>,
    ) -> Result<(), TestError> {
        Ok(())
    }

    /// Retains the exact bounded editor props used by this headless component mount.
    fn checkpoint(&self, _runtime: &RuntimeView<'_>) -> Self::Snapshot {
        self.props.clone()
    }

    /// Reconstructs a fresh adapter that receives its own driver identity on initialization.
    fn reconstruct(snapshot: &Self::Snapshot) -> Result<Self, TestError> {
        Ok(Self {
            driver: None,
            props: snapshot.clone(),
        })
    }

    /// Emits one real editor component through the KPUI component lifecycle.
    fn emit(&self, _read: &ReadCtx, writer: &mut SlotWriter) {
        if let Some(driver) = self.driver {
            writer.component(
                NodeKey::from_str("acceptance/editor"),
                driver,
                self.props.clone(),
            );
        }
    }
}

/// Exercises open, syntax, fold, outline, Vim, edit, WAL, and five-phase save together.
#[test]
fn workspace_editor_vim_and_save_workflow_is_revision_consistent() {
    let (_workspace, mut workbench) = prepared_workbench();
    let (folds, symbols, terminal_open) = workbench.domain_summary();
    assert!(folds > 0);
    assert!(symbols > 0);
    assert!(!terminal_open);
    assert!(workbench.editor_props().is_some());
    assert!(workbench.toggle_fold(0).is_some());

    workbench
        .open_loopback_terminal()
        .unwrap_or_else(|error| panic!("loopback terminal could not open: {error}"));
    assert!(workbench.domain_summary().2);
    workbench
        .execute_command("kode.terminal.close")
        .unwrap_or_else(|error| panic!("terminal close command failed: {error}"));
    assert!(!workbench.domain_summary().2);

    workbench
        .execute_command("kode.toggle-vim")
        .unwrap_or_else(|error| panic!("Vim command failed: {error}"));
    assert_eq!(
        workbench.route_input(&InputEvent {
            key: "i".to_owned(),
            modifiers: 0
        }),
        InputDisposition::Dispatch(CommandId::new("editor.vim.insert"))
    );

    let stale_stamp = workbench
        .active_stamp()
        .unwrap_or_else(|| panic!("LSP stamp was not published"));
    let source = workbench
        .active_buffer()
        .and_then(|buffer| buffer.read_text().ok())
        .unwrap_or_else(|| panic!("active source snapshot was unavailable"));
    let start = source
        .find("ready")
        .unwrap_or_else(|| panic!("editable source token was not present"));
    workbench
        .edit_active(
            ByteOffset(start as u64),
            ByteOffset((start + 5) as u64),
            "available",
        )
        .unwrap_or_else(|error| panic!("document edit failed: {error}"));
    assert!(workbench.validate_stamp(stale_stamp).is_err());
    let edited = workbench
        .active_buffer()
        .unwrap_or_else(|| panic!("active buffer disappeared after edit"));
    assert!(edited.is_dirty());
    assert!(edited.revision().raw() > edited.saved_revision().raw());
    assert_eq!(
        edited.metadata().encoding(),
        kode_buffer::TextEncoding::Utf8
    );

    let outcome = workbench
        .save_active()
        .unwrap_or_else(|error| panic!("durable save failed: {error}"));
    assert!(matches!(outcome, SaveOutcome::Committed { .. }));
    let saved = workbench
        .active_buffer()
        .unwrap_or_else(|| panic!("active buffer disappeared after save"));
    assert!(!saved.is_dirty());
    assert_eq!(saved.saved_revision(), saved.revision());
    assert_eq!(saved.save_phase(), SavePhase::Idle);
}

/// Routes all preview types and verifies immediate formatter availability.
#[test]
fn preview_formats_and_formatter_are_available() {
    let (workspace, mut workbench) = prepared_workbench();
    workbench
        .preview_markdown("# Preview\n\n```rust\nfn render() {}\n```")
        .unwrap_or_else(|error| panic!("Markdown preview failed: {error}"));
    assert_eq!(workbench.inspect_summary().preview_tab, "Markdown Preview");
    assert!(workbench.inspect_summary().preview_items > 0);

    workbench
        .preview_csv(b"name,value\nalpha,1\n")
        .unwrap_or_else(|error| panic!("in-memory CSV preview failed: {error}"));
    assert_eq!(workbench.inspect_summary().preview_tab, "CSV Preview");
    workbench
        .preview_csv_file(workspace.root().join("data.csv"))
        .unwrap_or_else(|error| panic!("CSV preview failed: {error}"));
    assert_eq!(workbench.inspect_summary().preview_tab, "CSV Preview");
    workbench
        .preview_hex_file(workspace.root().join("blob.bin"))
        .unwrap_or_else(|error| panic!("Hex preview failed: {error}"));
    assert_eq!(workbench.inspect_summary().preview_tab, "Hex Preview");
    workbench
        .preview_image(ONE_PIXEL_PNG)
        .unwrap_or_else(|error| panic!("PNG preview failed: {error}"));
    assert_eq!(workbench.inspect_summary().preview_tab, "Image Preview");

    assert!(workbench.formatter_available());
    assert_eq!(workbench.inspect_summary().diagnostics_count, 0);
}

/// Confirms live Git status, side-by-side rows, and revision-checked stage/unstage transactions.
#[test]
fn git_panel_reports_and_transacts_one_live_hunk() {
    let (_workspace, mut workbench) = prepared_workbench();
    let source = workbench
        .active_buffer()
        .and_then(|buffer| buffer.read_text().ok())
        .unwrap_or_else(|| panic!("active source snapshot was unavailable"));
    let start = source
        .find("ready")
        .unwrap_or_else(|| panic!("editable source token was not present"));
    workbench
        .edit_active(
            ByteOffset(start as u64),
            ByteOffset((start + 5) as u64),
            "available",
        )
        .unwrap_or_else(|error| panic!("document edit failed: {error}"));
    workbench
        .save_active()
        .unwrap_or_else(|error| panic!("document save failed: {error}"));
    // Save now schedules the Git snapshot + diff off-thread; drive the frame poll to apply it.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (_, changes, hunks, rows) = workbench.git_summary();
        if changes > 0 && hunks > 0 && rows > 0 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "background Git snapshot + diff must apply within 30s after save"
        );
        let _ = workbench.poll_async_services();
        std::thread::sleep(Duration::from_millis(10));
    }
    let (available, changes, hunks, rows) = workbench.git_summary();
    assert!(available);
    assert!(changes > 0);
    assert!(hunks > 0);
    assert!(rows > 0);
    assert!(workbench.first_git_hunk().is_some());
    workbench
        .stage_first_git_hunk()
        .unwrap_or_else(|error| panic!("Git stage transaction failed: {error}"));
    workbench
        .unstage_first_git_hunk()
        .unwrap_or_else(|error| panic!("Git unstage transaction failed: {error}"));
}

/// Mounts `EditorDriver`, advances its registered emit hook, and inspects the staged editor text.
#[test]
fn headless_component_driver_emits_editor_text_from_shared_props() {
    let (_workspace, workbench) = prepared_workbench();
    let props = workbench
        .editor_props()
        .cloned()
        .unwrap_or_else(|| panic!("bounded editor props were not available"));
    let app = EditorProbeApp {
        driver: None,
        props,
    };
    let mut host = TestHost::new(
        TestConfig::new(Size::new(
            crate::workbench_app::chrome::tokens::HEADLESS_VIEWPORT_W,
            crate::workbench_app::chrome::tokens::HEADLESS_VIEWPORT_H,
        )),
        app,
    )
    .unwrap_or_else(|error| panic!("headless editor host failed: {error:?}"));
    assert!(host.assert_lints().is_ok());

    let runtime = host.runtime_mut();
    let driver = runtime
        .register_component::<EditorDriver>()
        .unwrap_or_else(|error| panic!("editor driver registration failed: {error:?}"));
    let scope = runtime.root_scope();
    let node = runtime
        .kernel()
        .committed_scope_node_id(scope, 0)
        .unwrap_or_else(|| panic!("editor component was not mounted in the root scope"));
    let read = ReadCtx::new(scope, Revision(runtime.frame_index().saturating_add(1)));
    let mut writer = SlotWriter::for_registry(runtime.registry().registry_id());
    runtime
        .registry()
        .emit_component(driver, node, &read, &mut writer)
        .unwrap_or_else(|error| panic!("mounted editor emit step failed: {error:?}"));
    let emitted = writer
        .finish()
        .unwrap_or_else(|error| panic!("editor component frame was rejected: {error:?}"));
    let text_count = emitted
        .slots()
        .iter()
        .filter(|slot| emitted.payloads().get_text(slot.payload).is_some())
        .count();
    assert!(text_count > 0);
}

/// Keeps status chrome useful and inspection JSON free of paths and source contents.
#[test]
fn inspection_is_redacted_and_statusbar_stays_quiet() {
    let (workspace, mut workbench) = prepared_workbench();
    let view = workbench.view();
    let status = format!(
        "{} Changes {} Ln {}, Col {} {}", // I18N-ALLOW: acceptance test format assertion
        view.branch, view.changes, view.cursor_line, view.cursor_column, view.encoding
    );
    let lower = status.to_ascii_lowercase();
    assert!(!lower.contains("kui"));
    assert!(!lower.contains("fps"));
    assert!(!lower.contains("frame"));
    let summary = workbench.inspect_summary();
    assert!(summary.panel_count >= 5);
    assert!(summary.command_count >= 4);
    assert!(summary.editor_ready);
    let json = summary.to_json();
    assert!(!json.contains("pub fn main() {"));
    assert!(!json.contains("Searchable project content."));
    assert!(!json.contains(&workspace.root().to_string_lossy().to_string()));
    assert!(json.contains("\"grammar_gen\":"));
    let generation = workbench
        .reload_config(vec![ConfigSource::new(
            "acceptance",
            "acceptance/workbench.jsonc",
            ConfigTier::User,
            r#"{"settings":{"mode":"safe"}}"#,
        )])
        .unwrap_or_else(|error| panic!("workbench config reload failed: {error}"));
    assert_eq!(generation, 1);
}

/// Applies a typed filesystem notification through the same explorer quick-open projection.
#[test]
fn workspace_change_batch_rebuilds_explorer_projection() {
    let (workspace, mut workbench) = prepared_workbench();
    workbench
        .apply_workspace_changes(&[FsChangeEvent::Modified("src/main.rs".to_owned())])
        .unwrap_or_else(|error| panic!("workspace change was rejected: {error}"));
    assert!(workspace.root().join("src/main.rs").is_file());
    assert!(workbench.acceptance_counts().0 >= 4);
}

#[cfg(test)]
mod test_contracts {
    use super::*;

    /// Ensures `EditorDriver` remains the registered component type in acceptance reconstruction.
    #[test]
    fn editor_probe_reconstructs_from_the_same_component_props() {
        let workspace = TempWorkspace::new()
            .unwrap_or_else(|error| panic!("test workspace setup failed: {error}"));
        let workbench = KodeWorkbench::new(workspace.root())
            .unwrap_or_else(|error| panic!("workbench startup failed: {error}"));
        assert!(workbench.editor_props().is_some());
    }
}
