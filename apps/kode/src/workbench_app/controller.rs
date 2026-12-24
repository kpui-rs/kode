// @author kongweiguang

//! Stateful product controller joining workspace, documents, services, and preview panels.

mod actions;
mod view;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kode_buffer::{ByteOffset, SaveOutcome, TextBuffer};
use kode_core::search::{GlobalSearchEngine, SearchQuery};
use kode_core::services::CommandOwnerLease;
use kode_core::services::{
    CommandContext, CommandId, CommandRegistry, ContextKeyService, InputDisposition, InputEvent,
};
#[cfg(test)]
use kode_core::workbench::ConfigSource;
use kode_core::workbench::WorkbenchRuntime;
use kode_core::workspace::{StdWorkspaceFs, WorkspaceTree};
use kode_terminal::driver::TerminalTransport;

use super::commands::{CommandRuntime, WorkbenchAction, create_command_runtime};
use super::editor::{DocumentTab, EditorComposition};
use super::git::GitPanel;
use super::lsp::LspIntegration;
use super::preview::PreviewRouter;
use super::terminal::TerminalSlot;
use super::util::{cursor_coordinates, next_document_id};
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
    #[allow(
        dead_code,
        reason = "The interactive workbench host dispatches commands through this registry."
    )]
    commands: CommandRegistry,
    command_leases: Vec<CommandOwnerLease>,
    pending_actions: Arc<Mutex<Vec<WorkbenchAction>>>,
    documents: BTreeMap<String, DocumentTab>,
    active_document: Option<String>,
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
        } = create_command_runtime()?;
        let mut editor = EditorComposition::new()?;
        let buffer = TextBuffer::new(DEFAULT_DOCUMENT)
            .map_err(|error| format!("welcome document could not be created: {error}"))?;
        let tab = DocumentTab::new("main.rs", buffer);
        editor.refresh(&tab)?;
        let mut documents = BTreeMap::new();
        documents.insert(tab.display_path().to_owned(), tab);
        let terminal = TerminalSlot::new();
        let git = GitPanel::new(root.clone());
        let preview = PreviewRouter::default();
        let trust = runtime.trust().current();
        let mut lsp = LspIntegration::new(trust)?;
        if let Some(tab) = documents.values().next() {
            lsp.refresh_stamp(tab.buffer(), editor.grammar_generation())?;
        }
        let _service_views = (
            runtime.themes(),
            runtime.keymaps(),
            runtime.tasks(),
            runtime.dock_presets(),
            runtime.sessions(),
            runtime.recovery(),
        );
        let initial_directory = explorer
            .snapshot()
            .rows
            .into_iter()
            .find(|row| row.depth == 1 && row.has_children)
            .map(|row| row.path);
        let mut workbench = Self {
            root,
            explorer,
            search,
            runtime,
            commands,
            command_leases,
            pending_actions,
            documents,
            active_document: Some("main.rs".to_owned()),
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
        let startup_document = ["apps/kode/src/main.rs", "src/main.rs"]
            .into_iter()
            .find(|candidate| workbench.root.join(candidate).is_file());
        if let Some(path) = startup_document {
            workbench.open_file(path)?;
        }
        Ok(workbench)
    }

    /// Queues an asynchronous folder expansion for the next workbench frame.
    pub(crate) fn expand_directory(&mut self, relative_directory: &str) -> Result<(), String> {
        self.explorer
            .request_expand(relative_directory.to_owned())
            .map_err(|error| format!("explorer expansion could not start: {error}"))
    }

    /// Polls completed explorer and search generations on the app-owned frame boundary.
    pub(crate) fn poll_services(&mut self) -> (usize, usize) {
        (self.poll_explorer(), self.poll_search())
    }

    /// Applies watcher batches after the interactive host receives filesystem notifications.
    #[allow(
        dead_code,
        reason = "The native workbench host connects filesystem notifications to this handler."
    )]
    pub(crate) fn apply_workspace_changes(
        &mut self,
        events: &[kode_core::workspace::FsChangeEvent],
    ) -> Result<(), String> {
        self.explorer
            .apply_changes(events)
            .map_err(|error| format!("workspace changes could not be applied: {error}"))
    }

    /// Applies completed explorer work without joining any still-running directory worker.
    pub(crate) fn poll_explorer(&mut self) -> usize {
        self.explorer
            .poll_updates()
            .into_iter()
            .filter(Result::is_ok)
            .count()
    }

    /// Starts a generation-aware global search over the workspace source.
    pub(crate) fn search(&mut self, query: impl Into<String>) -> Result<(), String> {
        self.search
            .update_query(SearchQuery::new(query))
            .map(|_| ())
            .map_err(|error| format!("workspace search could not start: {error}"))
    }

    /// Polls only ready search batches and returns the newly accepted result count.
    pub(crate) fn poll_search(&mut self) -> usize {
        self.search.poll_updates()
    }

    /// Opens one canonical file beneath the workspace root and recovers its latest complete WAL.
    pub(crate) fn open_file(&mut self, relative_path: &str) -> Result<(), String> {
        let requested = self.root.join(relative_path);
        let path = std::fs::canonicalize(&requested)
            .map_err(|error| format!("document could not be opened: {error}"))?;
        if !path.starts_with(&self.root) || !path.is_file() {
            return Err("document path is outside the active workspace".to_owned());
        }
        let id = next_document_id();
        let buffer = TextBuffer::open_recovering(&path, id)
            .map_err(|error| format!("document buffer could not be opened: {error}"))?;
        let relative = path
            .strip_prefix(&self.root)
            .map_err(|_| "document path is outside the active workspace".to_owned())?
            .to_string_lossy()
            .replace('\\', "/");
        self.documents
            .entry(relative.clone())
            .or_insert_with(|| DocumentTab::new(relative.clone(), buffer));
        self.active_document = Some(relative);
        self.refresh_active_document()
    }

    /// Applies one editor transaction and republishes dependent revisions from the host input path.
    #[allow(
        dead_code,
        reason = "The interactive editor host routes validated document edits through this owner."
    )]
    pub(crate) fn edit_active(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
    ) -> Result<(), String> {
        let key = self
            .active_document
            .clone()
            .ok_or_else(|| "there is no active document".to_owned())?;
        let cursor = {
            let tab = self
                .documents
                .get_mut(&key)
                .ok_or_else(|| "active document state is unavailable".to_owned())?;
            tab.buffer_mut()
                .apply_edit(start, end, replacement)
                .map_err(|error| format!("document edit was rejected: {error}"))?;
            let cursor = cursor_coordinates(
                tab.buffer(),
                start.0.saturating_add(replacement.len() as u64),
            );
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
            if tab.buffer().metadata().path().is_some() {
                let _ = self.git.refresh_diff(tab.display_path(), tab.buffer());
            }
            cursor
        };
        if let Some((line, column)) = cursor {
            self.cursor_line = line;
            self.cursor_column = column;
        }
        self.git.refresh();
        Ok(())
    }

    /// Saves the active buffer through its delta WAL and five-phase durable publication state machine.
    pub(crate) fn save_active(&mut self) -> Result<SaveOutcome, String> {
        let key = self
            .active_document
            .clone()
            .ok_or_else(|| "there is no active document".to_owned())?;
        let outcome = {
            let tab = self
                .documents
                .get_mut(&key)
                .ok_or_else(|| "active document state is unavailable".to_owned())?;
            let outcome = tab
                .buffer_mut()
                .save()
                .map_err(|error| format!("document save failed: {error}"))?;
            if tab.buffer().metadata().path().is_some() {
                let _ = self.git.refresh_diff(tab.display_path(), tab.buffer());
            }
            outcome
        };
        self.git.refresh();
        Ok(outcome)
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
        self.commands
            .execute(
                &command_id,
                &CommandContext::default(),
                &ContextKeyService::default(),
            )
            .map_err(|error| format!("workbench command failed: {error:?}"))?;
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

    /// Refreshes all active-document projections after an open or a successful save.
    fn refresh_active_document(&mut self) -> Result<(), String> {
        let key = self
            .active_document
            .clone()
            .ok_or_else(|| "there is no active document".to_owned())?;
        {
            let tab = self
                .documents
                .get(&key)
                .ok_or_else(|| "active document state is unavailable".to_owned())?;
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
            if tab.buffer().metadata().path().is_some() {
                let _ = self.git.refresh_diff(tab.display_path(), tab.buffer());
            }
        }
        self.git.refresh();
        Ok(())
    }
}

/// Recovers poisoned controller locks without discarding the last owned state.
fn lock_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
