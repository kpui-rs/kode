// @author kongweiguang

//! Stateful product controller joining workspace, documents, services, and preview panels.

mod actions;
pub(crate) mod cli_launch;
mod close;
mod cursor;
mod documents;
pub(crate) mod drop_handler;
pub(crate) mod editor_ops;
pub(crate) mod explorer_ops;
pub(crate) mod fold_layout;
pub(crate) mod fs_helpers;
pub(crate) mod git_commit;
pub(crate) mod git_log;
pub(crate) mod git_multi_repo;
pub(crate) mod lsp;
mod lsp_auto;
mod multi_root;
mod p1_services;
mod plugin_ctrl;
mod search_replace;
mod session_host;
pub(crate) use session_host::{SessionPersistKey, msg_affects_session, persist_default_session, persist_if_session_changed};
mod git_log_overlay_state;
pub(crate) mod split_groups;
mod split_view;
mod startup;
mod view;
mod workspace;
mod workspace_dialog_state;

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[cfg(test)]
use kode_buffer::TextBuffer;
use kode_core::services::CommandOwnerLease;
use kode_core::services::{
    CloseNegotiationReport, CommandContext, CommandId, CommandRegistry, ContextKeyService,
    DocumentId, DocumentRegistry, InputDisposition, InputEvent, SaveStatusRecord, ViewId,
};
#[cfg(test)]
use kode_core::workbench::ConfigSource;
use kode_core::workbench::WorkbenchRuntime;
use kode_core::workspace::{CreateKind, FileOpLifecycle, IgnoreTraversal};
#[cfg(test)]
use kode_terminal::driver::TerminalTransport;

use self::cursor::ViewCursorState;
pub(crate) use self::git_log::{
    CommitMenuExecution, DIFF_HORIZONTAL_SCROLL_COLS, DiffViewData, GitDetailsTab,
    GitLogController, GitLogViewData,
};
pub(crate) use self::split_view::SecondaryPaneView;
use self::split_view::{first_expandable_directory, lock_recover, mount_workspace_projections};
pub(crate) use self::view::{CommittedPaneHeights, RegionFrameParams};
use super::clipboard::FileClipboard;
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
use crate::explorer::ExplorerController;
use crate::search_panel::SearchPanelController;

/// Empty backing buffer for the non-text Welcome page tab (never holds fake source code).
const WELCOME_EMPTY_TEXT: &str = "";

/// Shared, stateful controller used by native runtime composition and headless acceptance.
#[derive(Debug)]
pub(crate) struct KodeWorkbench {
    root: PathBuf,
    file_ops: FileOpLifecycle,
    clipboard: FileClipboard,
    show_ignored_files: bool,
    explorer_view_options: view::ExplorerViewOptions,
    explorer: ExplorerController,
    workspace_watcher: Option<kode_core::workspace::WorkspaceWatcher>,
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
    diff_view_active: bool,
    git_refresh_dirty: bool,
    git_auto_refresh: bool,
    git_allow_repository_hooks: bool,
    wake: Option<crate::fixture::host::AsyncWakeHandle>,
    startup_settings: Option<super::shell_state::SettingsState>,
    #[cfg(test)]
    forced_pending_wal: std::collections::BTreeSet<DocumentId>,
    editor: EditorComposition,
    terminal: TerminalSlot,
    git: GitPanel,
    git_service: Option<Arc<kode_git::SharedGitService>>,
    git_multi: git_multi_repo::GitMultiRepoState,
    explorer_cache: std::cell::RefCell<view::ExplorerProjectionCache>,
    git_log: GitLogController,
    preview: PreviewRouter,
    lsp: LspIntegration,
    lsp_auto: lsp_auto::AutoLspState,
    pub(crate) plugin_service: super::services::plugin_service::PluginService,
    view_states: BTreeMap<ViewId, ViewCursorState>,
    undo_history: BTreeMap<DocumentId, editor_ops::DocumentUndoState>,
    service_errors: VecDeque<String>,
    cursor_line: u64,
    cursor_column: u64,
    visible_lines: u64,
    visible_cols: usize,
    last_terminal_rows: usize,
    editor_row_height_px: f32,
    pane_heights: CommittedPaneHeights,
    tabs_gen: u64,
    #[cfg(test)]
    region_build_counters: view::RegionBuildCounters,
    w8: workspace_dialog_state::Wave8ControllerState,
    startup: startup::StartupHydrationState,
}

impl KodeWorkbench {
    /// Opens one workspace root synchronously (retained for tests and CLI summary modes).
    pub(crate) fn new(root: impl AsRef<Path>) -> Result<Self, String> {
        Self::new_with_mode(root, true)
    }

    /// Creates a pure in-memory skeleton workbench with zero Git or file-content blocking I/O.
    pub(crate) fn new_skeleton(root: impl AsRef<Path>) -> Result<Self, String> {
        Self::new_with_mode(root, false)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "Initializes all controller subsystems in one constructor"
    )]
    fn new_with_mode(root: impl AsRef<Path>, eager_sync: bool) -> Result<Self, String> {
        let root = Self::canonical_root(root.as_ref())?;
        let (explorer, search) = mount_workspace_projections(&root, eager_sync)?;
        let CommandRuntime {
            runtime,
            registry: commands,
            leases: command_leases,
            pending_actions,
            dispatch: _command_dispatch,
        } = create_command_runtime()?;
        let mut registry = DocumentRegistry::new();
        registry
            .open_welcome(WELCOME_EMPTY_TEXT)
            .map_err(|error| format!("welcome document could not be created: {error}"))?;
        let mut editor = EditorComposition::new()?;
        let mut lsp = LspIntegration::new()?;
        editor_ops::refresh_initial_document(&registry, &mut editor, &mut lsp)?;
        let _service_views = (
            runtime.themes(),
            runtime.tasks(),
            runtime.dock_presets(),
            runtime.sessions(),
            runtime.recovery(),
        );
        let initial_directory = eager_sync
            .then(|| first_expandable_directory(&explorer))
            .flatten();
        let file_ops = FileOpLifecycle::new(root.clone());
        let plugin_service = super::services::plugin_service::PluginService::new(Some(&root), &Default::default(), false);
        let (git_service, git, git_log, w8, startup) = Self::build_startup_parts(&root, eager_sync);
        let mut workbench = Self {
            git, git_log, git_service,
            git_multi: git_multi_repo::GitMultiRepoState::new(!eager_sync),
            w8,
            startup,
            root, file_ops, clipboard: FileClipboard::default(), show_ignored_files: false,
            explorer_view_options: view::ExplorerViewOptions::default(),
            explorer,
            workspace_watcher: None,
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
            diff_view_active: false,
            git_refresh_dirty: false,
            git_auto_refresh: true,
            git_allow_repository_hooks: false,
            wake: None,
            startup_settings: None,
            #[cfg(test)]
            forced_pending_wal: std::collections::BTreeSet::new(),
            editor,
            terminal: TerminalSlot::new(),
            explorer_cache: std::cell::RefCell::new(view::ExplorerProjectionCache::default()),
            preview: PreviewRouter::default(),
            lsp, lsp_auto: lsp_auto::AutoLspState::default(), plugin_service,
            view_states: BTreeMap::new(),
            undo_history: BTreeMap::new(),
            service_errors: VecDeque::new(),
            cursor_line: 1,
            cursor_column: 1,
            visible_lines: 24,
            visible_cols: 60,
            last_terminal_rows: 24,
            editor_row_height_px: crate::theme::metrics::code_line_height_px(f32::from(crate::workbench_app::shell_state::statusbar_prefs::DEFAULT_CODE_FONT_SIZE_PX)),
            pane_heights: CommittedPaneHeights::default(),
            tabs_gen: 1,
            #[cfg(test)]
            region_build_counters: view::RegionBuildCounters::default(),
        };
        if eager_sync {
            Self::finish_init(&mut workbench, initial_directory)?;
        }
        Ok(workbench)
    }

    /// Mounts the same terminal driver through its deterministic test transport.
    #[cfg(test)]
    pub(crate) fn open_loopback_terminal(
        &mut self,
    ) -> Result<kode_terminal::TerminalSessionId, String> {
        self.terminal.open(TerminalTransport::LoopbackForTests)
    }

    /// Closes the active terminal session and releases its helper-owned resources.
    pub(crate) fn close_terminal(&mut self) {
        let _ = self.terminal.close_active();
    }

    /// Detaches terminal view metadata when the dock hides or moves without dropping sessions.
    pub(crate) fn detach_terminal_view(&self) {
        self.terminal.detach_active_view();
    }

    /// Returns the number of live managed terminal sessions.
    #[cfg(test)]
    pub(crate) fn terminal_session_count(&self) -> usize {
        self.terminal.open_count()
    }

    /// Returns the number of active bindings registered in `WorkbenchRuntime::keymaps()`.
    #[allow(dead_code, reason = "Exposed for Keys settings projection once wired")]
    pub(crate) fn active_keymap_binding_count(&self) -> usize {
        self.runtime.keymaps().bindings().len()
    }

    /// Exposes the managed terminal slot for input routing and lifecycle assertions.
    pub(crate) const fn terminal_slot(&self) -> &TerminalSlot {
        &self.terminal
    }

    /// Returns whether the bottom Diff toolbar is currently visible for drawer threshold math.
    pub(crate) const fn is_diff_toolbar_active(&self) -> bool {
        self.diff_view_active || self.git_log.is_diff_active()
    }

    /// Sets the explicit opt-in for repository-provided Git hooks.
    #[allow(
        dead_code,
        reason = "Security opt-in setter paired with git_allow_repository_hooks setting state"
    )]
    pub(crate) fn set_git_allow_repository_hooks(&mut self, allow: bool) {
        self.git_allow_repository_hooks = allow;
    }

    /// Returns whether repository-provided Git hooks were explicitly allowed.
    #[allow(
        dead_code,
        reason = "Security opt-in getter paired with git_allow_repository_hooks setting state"
    )]
    pub(crate) const fn git_allow_repository_hooks(&self) -> bool {
        self.git_allow_repository_hooks
    }

    /// Provides mutable access to the Diff and 3-pane Git Log controller.
    pub(crate) fn git_log_mut(&mut self) -> &mut GitLogController {
        &mut self.git_log
    }

    /// Provides read-only access to the Diff and 3-pane Git Log controller.
    pub(crate) const fn git_log(&self) -> &GitLogController {
        &self.git_log
    }

    /// Syncs the drawer threshold flag whenever the Diff viewer opens or closes.
    pub(crate) fn sync_diff_active(&mut self) {
        self.diff_view_active = self.git_log.is_diff_active();
    }

    /// Toggles explicit Diff toolbar presentation independent of background Git diff rows.
    #[cfg(test)]
    pub(crate) fn set_diff_view_active(&mut self, active: bool) {
        self.diff_view_active = active;
    }

    /// Returns the active directory base path used as default parent for new file/folder prompts.
    pub(crate) fn active_entry_base_dir(&self) -> String {
        let Some(selected) = self.explorer.selected_path() else {
            return String::new();
        };
        if let Some((parent, _)) = selected.rsplit_once('/') {
            parent.to_string()
        } else {
            String::new()
        }
    }

    /// Validates and creates one file or directory beneath `base_dir`, refreshing Explorer.
    pub(crate) fn create_entry(
        &mut self,
        base_dir: &str,
        relative_input: &str,
        is_dir: bool,
    ) -> Result<String, String> {
        let trimmed = relative_input.trim().replace('\\', "/");
        if trimmed.is_empty() {
            return Err("entry path cannot be empty".to_string());
        }
        if trimmed.starts_with('/') || trimmed.split('/').any(|seg| seg == ".." || seg.is_empty()) {
            return Err(
                "entry path must be a valid relative path inside the workspace".to_string(),
            );
        }
        let full_rel = if base_dir.trim().is_empty() {
            trimmed
        } else {
            format!("{}/{trimmed}", base_dir.trim_matches('/'))
        };
        let kind = if is_dir {
            CreateKind::Directory
        } else {
            CreateKind::File
        };
        self.file_ops
            .create(Path::new(&full_rel), kind)
            .map_err(|error| format!("entry creation failed: {error}"))?;
        self.refresh_workspace()?;
        if !is_dir {
            self.open_file(&full_rel)?;
        }
        Ok(full_rel)
    }

    /// Toggles Explorer ignore traversal between `RespectRules` and `BrowseIgnored`.
    pub(crate) fn toggle_ignored_files(&mut self) -> Result<bool, String> {
        self.show_ignored_files = !self.show_ignored_files;
        let policy = if self.show_ignored_files {
            IgnoreTraversal::BrowseIgnored
        } else {
            IgnoreTraversal::RespectRules
        };
        self.explorer
            .set_ignore_traversal(policy)
            .map_err(|error| format!("explorer ignore policy update failed: {error}"))?;
        Ok(self.show_ignored_files)
    }

    /// Enables or disables modal interception without changing the normal input path.
    pub(crate) fn set_vim_enabled(&mut self, enabled: bool) {
        self.editor.set_vim_enabled(enabled);
    }

    /// Routes one normalized input event through the host's modal and keymap chain.
    pub(crate) fn route_input(&self, event: &InputEvent) -> InputDisposition {
        self.editor.intercept(event)
    }
    /// Exposes editor composition state for Vim status and fold inspection.
    pub(crate) const fn editor_composition(&self) -> &EditorComposition {
        &self.editor
    }

    /// Exposes mutable editor composition state for unit tests.
    #[cfg(test)]
    pub(crate) fn editor_composition_mut(&mut self) -> &mut EditorComposition {
        &mut self.editor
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

    /// Executes a registered command from the native palette or keybinding host.
    #[allow(dead_code, reason = "The interactive command palette and keymap host dispatch through this method.")]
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
