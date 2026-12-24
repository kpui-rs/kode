// @author kongweiguang

//! Stateful product controller joining workspace, documents, services, and preview panels.

mod actions;
mod close;
mod documents;
mod view;
mod workspace;

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[cfg(test)]
use kode_buffer::TextBuffer;
use kode_core::search::GlobalSearchEngine;
use kode_core::services::CommandOwnerLease;
use kode_core::services::{
    CloseNegotiationReport, CommandContext, CommandId, CommandRegistry, ContextKeyService,
    DocumentId, DocumentRegistry, InputDisposition, InputEvent, SaveStatusRecord,
};
#[cfg(test)]
use kode_core::workbench::ConfigSource;
use kode_core::workbench::WorkbenchRuntime;
use kode_core::workspace::{StdWorkspaceFs, WorkspaceTree};
use kode_terminal::driver::TerminalTransport;

#[cfg(test)]
use super::commands::CommandDispatchState;
use super::commands::{
    CommandRuntime, DispatchTargetGuard, PendingCommand, create_command_runtime,
};
use super::editor::EditorComposition;
use super::git::GitPanel;
use super::lsp::LspIntegration;
use super::preview::PreviewRouter;
use super::terminal::TerminalSlot;
use super::util::startup_entry_file;
use crate::explorer::ExplorerController;
use crate::search_panel::SearchPanelController;

const DEFAULT_DOCUMENT: &str =
    "fn main() {\n    let project = \"kode\";\n    println!(\"{project}\");\n}\n";

/// Shared, stateful controller used by native runtime composition and headless acceptance.
#[derive(Debug)]
pub(crate) struct KodeWorkbench {
    root: PathBuf,
    explorer: ExplorerController,
    search: SearchPanelController,
    runtime: WorkbenchRuntime,
    commands: CommandRegistry,
    command_leases: Vec<CommandOwnerLease>,
    pending_actions: Arc<Mutex<VecDeque<PendingCommand>>>,
    #[cfg(test)]
    command_dispatch: Arc<Mutex<CommandDispatchState>>,
    registry: DocumentRegistry,
    save_issues: BTreeMap<DocumentId, SaveStatusRecord>,
    last_save_status: Option<SaveStatusRecord>,
    pending_close_report: Option<CloseNegotiationReport>,
    git_refresh_dirty: bool,
    #[cfg(test)]
    forced_pending_wal: std::collections::BTreeSet<DocumentId>,
    editor: EditorComposition,
    terminal: TerminalSlot,
    git: GitPanel,
    preview: PreviewRouter,
    lsp: LspIntegration,
    cursor_line: u64,
    cursor_column: u64,
}

impl KodeWorkbench {
    /// Opens one workspace root and assembles all product domains around stable owners.
    pub(crate) fn new(root: impl AsRef<Path>) -> Result<Self, String> {
        let root = std::fs::canonicalize(root.as_ref())
            .map_err(|error| format!("workspace root could not be opened: {error}"))?;
        let workspace_fs = Arc::new(StdWorkspaceFs::new(root.clone()));
        let root_label = root
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .filter(|label| !label.is_empty())
            .unwrap_or("workspace");
        let mut workspace = WorkspaceTree::new(root_label, workspace_fs)
            .map_err(|error| format!("workspace tree could not be created: {error}"))?;
        workspace
            .expand_dir("")
            .map_err(|error| format!("workspace root could not be projected: {error}"))?;
        let explorer = ExplorerController::mount(workspace.clone())
            .map_err(|error| format!("explorer controller could not be mounted: {error}"))?;
        let engine = GlobalSearchEngine::from_source(workspace.search_source(), 2);
        let search = SearchPanelController::mount(engine);
        let CommandRuntime {
            runtime,
            registry: commands,
            leases: command_leases,
            pending_actions,
            dispatch: _command_dispatch,
        } = create_command_runtime()?;
        let mut registry = DocumentRegistry::new();
        registry
            .open_welcome(DEFAULT_DOCUMENT)
            .map_err(|error| format!("welcome document could not be created: {error}"))?;
        let mut editor = EditorComposition::new()?;
        let terminal = TerminalSlot::new();
        let git = GitPanel::new(root.clone());
        let preview = PreviewRouter::default();
        let trust = runtime.trust().current();
        let mut lsp = LspIntegration::new(trust)?;
        refresh_initial_document(&registry, &mut editor, &mut lsp)?;
        let _service_views = (
            runtime.themes(),
            runtime.keymaps(),
            runtime.tasks(),
            runtime.dock_presets(),
            runtime.sessions(),
            runtime.recovery(),
        );
        let initial_directory = first_expandable_directory(&explorer);
        let mut workbench = Self {
            root,
            explorer,
            search,
            runtime,
            commands,
            command_leases,
            pending_actions,
            #[cfg(test)]
            command_dispatch: _command_dispatch,
            registry,
            save_issues: BTreeMap::new(),
            last_save_status: None,
            pending_close_report: None,
            git_refresh_dirty: false,
            #[cfg(test)]
            forced_pending_wal: std::collections::BTreeSet::new(),
            editor,
            terminal,
            git,
            preview,
            lsp,
            cursor_line: 1,
            cursor_column: 1,
        };
        if let Some(directory) = initial_directory {
            workbench.expand_directory(&directory)?;
        }
        if let Some(path) = startup_entry_file(&workbench.root) {
            workbench.open_file(path)?;
        }
        Ok(workbench)
    }

    /// Opens an actual terminal-driver state over the isolated single-binary helper transport.
    pub(crate) fn open_terminal(&mut self, command: impl Into<String>) -> Result<(), String> {
        self.terminal.open(TerminalTransport::Helper {
            command: command.into(),
        })
    }

    /// Mounts the same terminal driver through its deterministic test transport.
    #[cfg(test)]
    pub(crate) fn open_loopback_terminal(&mut self) -> Result<(), String> {
        self.terminal.open(TerminalTransport::LoopbackForTests)
    }

    /// Closes the active terminal session and releases its helper-owned resources.
    pub(crate) fn close_terminal(&mut self) {
        self.terminal.close();
    }

    /// Enables or disables modal interception without changing the normal input path.
    pub(crate) fn set_vim_enabled(&mut self, enabled: bool) {
        self.editor.set_vim_enabled(enabled);
    }

    /// Routes one normalized input event through the host's modal and keymap chain.
    #[allow(
        dead_code,
        reason = "The native input host forwards editor key events through this entry point."
    )]
    pub(crate) fn route_input(&self, event: &InputEvent) -> InputDisposition {
        self.editor.intercept(event)
    }

    /// Toggles a token-aware fold from the editor's interactive command path.
    #[allow(
        dead_code,
        reason = "The interactive editor host binds fold commands to this projection update."
    )]
    pub(crate) fn toggle_fold(&mut self, start_line: u64) -> Option<bool> {
        self.editor.folding_mut().toggle(start_line)
    }

    /// Opens Markdown through the shared syntax adapter from the preview-tab host path.
    #[allow(
        dead_code,
        reason = "The interactive preview host routes Markdown tabs through this adapter."
    )]
    pub(crate) fn preview_markdown(&mut self, source: &str) -> Result<(), String> {
        self.preview.open_markdown(source)
    }

    /// Opens a bounded CSV index from source bytes.
    #[cfg(test)]
    pub(crate) fn preview_csv(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.preview.open_csv_bytes(bytes)
    }

    /// Opens a streaming CSV index from the preview-tab host path.
    #[allow(
        dead_code,
        reason = "The interactive preview host routes CSV tabs through this bounded index."
    )]
    pub(crate) fn preview_csv_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        self.preview.open_csv_file(path)
    }

    /// Opens a paged hexadecimal view from the preview-tab host path.
    #[allow(
        dead_code,
        reason = "The interactive preview host routes Hex tabs through this seek-backed viewer."
    )]
    pub(crate) fn preview_hex_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        self.preview.open_hex_file(path)
    }

    /// Opens a decoded image from the preview-tab host path after dimension validation.
    #[allow(
        dead_code,
        reason = "The interactive preview host routes image tabs through the bounded decoder."
    )]
    pub(crate) fn preview_image(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.preview.open_image(bytes)
    }

    /// Publishes all declarative JSONC sources through the core's five-tier atomic resolver.
    #[cfg(test)]
    pub(crate) fn reload_config(&self, sources: Vec<ConfigSource>) -> Result<u64, String> {
        self.runtime
            .reload(sources)
            .map(|report| report.generation())
            .map_err(|error| format!("workbench configuration reload failed: {error}"))
    }

    /// Changes trust after an explicit user action in the workbench host.
    #[allow(
        dead_code,
        reason = "The interactive trust UI updates process authorization through this handler."
    )]
    pub(crate) fn set_workspace_trust(&mut self, trusted: bool) {
        let trust = self.runtime.trust();
        if trusted {
            trust.trust_workspace();
        } else {
            trust.revoke_trust();
        }
        self.lsp.update_trust(trust.current());
    }

    /// Executes a registered command from the native palette or keybinding host.
    #[allow(
        dead_code,
        reason = "The interactive command palette and keymap host dispatch through this method."
    )]
    pub(crate) fn execute_command(&mut self, id: &str) -> Result<(), String> {
        let command_id = CommandId::new(id);
        let target = self.command_target();
        let execution = {
            let _target_guard = DispatchTargetGuard::new(target);
            self.commands.execute(
                &command_id,
                &CommandContext::default(),
                &ContextKeyService::default(),
            )
        };
        execution.map_err(|error| format!("workbench command failed: {error:?}"))?;
        self.apply_queued_actions()
    }

    /// Returns the first active Git hunk identity for transaction acceptance coverage.
    #[cfg(test)]
    pub(crate) fn first_git_hunk(&self) -> Option<kode_git::HunkId> {
        self.git.first_hunk_id()
    }

    /// Stages the active snapshot's first hunk while checking the document revision.
    #[cfg(test)]
    pub(crate) fn stage_first_git_hunk(&self) -> Result<kode_git::GitCommitOutcome, String> {
        let hunk = self
            .git
            .first_hunk_id()
            .ok_or_else(|| "Git diff has no stageable hunk".to_owned())?;
        let revision = self
            .active_buffer()
            .map(TextBuffer::revision)
            .ok_or_else(|| "active buffer is unavailable".to_owned())?;
        self.git.stage_hunk(hunk, || revision)
    }

    /// Unstages the first hunk from the live index under the same optimistic revision guards.
    #[cfg(test)]
    pub(crate) fn unstage_first_git_hunk(&self) -> Result<kode_git::GitCommitOutcome, String> {
        let tab = self
            .active_tab()
            .ok_or_else(|| "active buffer is unavailable".to_owned())?;
        self.git
            .unstage_first_hunk(tab.display_path(), tab.buffer())
    }
}

/// Finds the first directory that startup should expand without scanning the full tree.
fn first_expandable_directory(explorer: &ExplorerController) -> Option<String> {
    explorer
        .snapshot()
        .rows
        .into_iter()
        .find(|row| row.depth == 1 && row.has_children)
        .map(|row| row.path)
}

/// Builds the first editor and language projections from the registry-owned welcome document.
fn refresh_initial_document(
    registry: &DocumentRegistry,
    editor: &mut EditorComposition,
    lsp: &mut LspIntegration,
) -> Result<(), String> {
    let tab = registry
        .active_document()
        .ok_or_else(|| "welcome document is unavailable".to_owned())?;
    editor.refresh(tab)?;
    lsp.refresh_stamp(tab.buffer(), editor.grammar_generation())
        .map(|_| ())
}

/// Recovers poisoned controller locks without discarding the last owned state.
fn lock_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
