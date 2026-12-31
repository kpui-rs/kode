// @author kongweiguang

//! Workbench controller adapter for Explorer right-click ops, keyboard nav, and reveal commands.
//!
//! Integration Owner wiring:
//! - Add `pub(crate) mod explorer_ops;` in `apps/kode/src/workbench_app/controller.rs`.
//! - Hold `explorer_ops: self::explorer_ops::ExplorerOpsController` on `KodeWorkbench`
//!   (or instantiate with `ExplorerOpsController::new(root.clone(), 1)`).
//! - After `confirm_rename` or `paste_into` returns `PathRewrite` entries, update open document
//!   paths inside `DocumentRegistry` and tab titles.

use std::path::{Path, PathBuf};

use kode_core::workspace::FileOpLifecycle;
use kpui::platform::PlatformCommand;
use kpui::prelude::WindowId;

pub(crate) mod batch_and_duplicate;

pub(crate) use self::batch_and_duplicate::ExplorerBatchTrashOutcome;
pub(crate) use crate::explorer::name_input::{NameInputOutcome, NameInputState};
pub(crate) use crate::explorer::ops::{
    DragDropOutcome, DropRejectReason, ExplorerClipboardMode, ExplorerDragState,
    ExplorerMenuAction, ExplorerOpError, ExplorerOpsState, ExplorerPasteOutcome, PathRewrite,
    selection_roots,
};
pub(crate) use crate::explorer::recent::RecentProjectsService;

/// Action emitted by the Explorer context menu back to the workbench reducer or platform host.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ExplorerMenuDispatch {
    OpenNewEntryPrompt { is_dir: bool, base_dir: String },
    RenameStarted,
    TrashConfirmationOpened,
    ClipboardStaged(ExplorerClipboardMode),
    PasteCompleted(ExplorerPasteOutcome),
    Duplicated(String),
    CopyClipboardText(String),
    OpenTerminalAt(PathBuf),
    PlatformCommand(PlatformCommand),
    ShowFileHistory(String),
    CompareWithBranch(String),
}

/// Controller-scoped wrapper coordinating `ExplorerOpsState`, drag, inline input, and recent.
#[derive(Clone, Debug)]
pub(crate) struct ExplorerOpsController {
    state: ExplorerOpsState,
    drag: ExplorerDragState,
    name_input: Option<NameInputState>,
    pending_trash_batch: Vec<String>,
    recent: RecentProjectsService,
}

impl ExplorerOpsController {
    /// Creates a new controller adapter bound to `workspace_root` and initial `workspace_gen`.
    #[must_use]
    pub(crate) fn new(workspace_root: PathBuf, workspace_gen: u64) -> Self {
        Self {
            state: ExplorerOpsState::new(workspace_root, workspace_gen),
            drag: ExplorerDragState::new(),
            name_input: None,
            pending_trash_batch: Vec::new(),
            recent: RecentProjectsService::in_memory(),
        }
    }

    /// Creates a controller adapter backed by a persistent recent-workspaces JSON store.
    #[must_use]
    pub(crate) fn with_recent_store(
        workspace_root: PathBuf, workspace_gen: u64, recent_store_path: PathBuf,
    ) -> Self {
        Self {
            state: ExplorerOpsState::new(workspace_root, workspace_gen),
            drag: ExplorerDragState::new(),
            name_input: None,
            pending_trash_batch: Vec::new(),
            recent: RecentProjectsService::load_or_default(recent_store_path),
        }
    }

    /// Starts a generation-fenced drag-and-drop move session for Explorer rows.
    pub(crate) fn begin_drag(&mut self, sources: Vec<String>, workspace_gen: u64) -> Result<(), ExplorerOpError> {
        self.drag.begin_drag(sources, workspace_gen)
    }

    /// Starts a threshold-gated drag session that arms only after moving `>= 4.0 px`.
    pub(crate) fn begin_drag_pending(
        &mut self, sources: Vec<String>, origin: (f32, f32), copy_mode: bool, workspace_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.drag.begin_drag_pending(sources, origin, copy_mode, workspace_gen)
    }

    /// Updates the hovered destination directory during an active drag-and-drop session.
    pub(crate) fn hover_drop_target(&mut self, target_dir: Option<String>) {
        self.drag.update_hover(target_dir);
    }

    /// Cancels any active drag-and-drop session cleanly.
    pub(crate) fn cancel_drag(&mut self) { self.drag.cancel_drag(); }

    /// Commits a validated drag-and-drop batch, returning open-document path rewrites or copies.
    pub(crate) fn commit_drop(
        &mut self, file_ops: &FileOpLifecycle, target_dir: &str, expected_gen: u64,
    ) -> Result<DragDropOutcome, DropRejectReason> {
        self.drag.commit_drop(file_ops, target_dir, expected_gen)
    }

    /// Returns whether an Explorer drag-and-drop session exists (pending or armed).
    #[must_use] pub(crate) fn drag_is_active(&self) -> bool { self.drag.is_active() }

    /// Returns the normalized source paths for the active Explorer drag session.
    #[must_use] pub(crate) fn drag_sources(&self) -> &[String] { self.drag.sources() }

    /// Returns the currently hovered drop directory during an active Explorer drag.
    #[must_use] pub(crate) fn drag_hover_dir(&self) -> Option<&str> { self.drag.hover_dir() }

    /// Returns mutable access to the active drag state machine.
    pub(crate) fn drag_mut(&mut self) -> &mut ExplorerDragState { &mut self.drag }

    /// Returns read-only access to the active drag state machine.
    #[must_use] pub(crate) const fn drag(&self) -> &ExplorerDragState { &self.drag }

    /// Returns read-only access to the underlying Explorer ops state machine.
    #[cfg(test)]
    #[must_use] pub(crate) const fn state(&self) -> &ExplorerOpsState { &self.state }

    /// Starts inline `F2` rename with stem pre-selection (`.gitignore` selects all).
    pub(crate) fn begin_inline_rename(
        &mut self, target_path: &str, is_dir: bool, expected_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.state.begin_rename(target_path, expected_gen)?;
        self.name_input = Some(NameInputState::for_rename(target_path.to_owned(), is_dir, expected_gen));
        Ok(())
    }

    /// Cancels the active inline `NameInput` session and clears backing rename state.
    pub(crate) fn cancel_inline_name_input(&mut self) {
        self.name_input = None;
        self.state.cancel_rename();
    }

    /// Returns read-only access to the active inline `NameInput` state.
    #[must_use] pub(crate) const fn name_input(&self) -> Option<&NameInputState> { self.name_input.as_ref() }

    /// Returns mutable access to the active inline `NameInput` state.
    pub(crate) fn name_input_mut(&mut self) -> Option<&mut NameInputState> { self.name_input.as_mut() }

    /// Validates and commits the active inline `NameInput`, retaining it on validation error.
    pub(crate) fn confirm_inline_name_input(
        &mut self, file_ops: &FileOpLifecycle, expected_gen: u64,
    ) -> Result<NameInputOutcome, String> {
        let Some(input) = self.name_input.as_mut() else { return Ok(NameInputOutcome::NoChange); };
        let outcome = input.execute(file_ops, expected_gen)?;
        self.name_input = None;
        self.state.cancel_rename();
        Ok(outcome)
    }

    /// Stages deduplicated root paths into the internal Explorer clipboard (`Ctrl+C`/`Ctrl+X`).
    pub(crate) fn stage_clipboard_roots(
        &mut self, mode: ExplorerClipboardMode, paths: &[String], expected_gen: u64,
    ) -> Result<usize, ExplorerOpError> {
        let roots = selection_roots(paths);
        let count = roots.len();
        self.state.stage_clipboard(mode, roots, expected_gen)?;
        Ok(count)
    }

    /// Pastes staged Explorer clipboard entries into `dest_dir` (Copy auto-suffixes collisions).
    pub(crate) fn paste_clipboard_into(
        &mut self, file_ops: &FileOpLifecycle, dest_dir: &str, expected_gen: u64,
    ) -> Result<ExplorerPasteOutcome, ExplorerOpError> {
        self.state.paste_into(file_ops, dest_dir, expected_gen)
    }

    /// Queues a deduplicated batch trash confirmation targeting DD-08's trash flow.
    pub(crate) fn request_trash_batch(
        &mut self, paths: &[String], expected_gen: u64,
    ) -> Result<Vec<String>, ExplorerOpError> {
        let roots = selection_roots(paths);
        let Some(first) = roots.first().cloned() else { return Ok(Vec::new()); };
        let is_dir = self.state.resolve_absolute_path(&first, expected_gen).is_ok_and(|abs| abs.is_dir());
        self.state.request_trash(&first, is_dir, expected_gen)?;
        self.pending_trash_batch = roots.clone();
        Ok(roots)
    }

    /// Returns mutable access to the underlying Explorer ops state machine.
    pub(crate) fn state_mut(&mut self) -> &mut ExplorerOpsState {
        &mut self.state
    }

    /// Drains any queued multi-select trash batch so callers trash every selected item.
    pub(crate) fn take_pending_trash_batch(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_trash_batch)
    }

    /// Clears any queued multi-select trash batch on cancel or single-target replacement.
    pub(crate) fn clear_pending_trash_batch(&mut self) {
        self.pending_trash_batch.clear();
    }

    /// Returns read-only access to the recent-projects persistence service.
    #[must_use]
    pub(crate) const fn recent(&self) -> &RecentProjectsService {
        &self.recent
    }

    /// Returns mutable access to the recent-projects persistence service.
    pub(crate) fn recent_mut(&mut self) -> &mut RecentProjectsService {
        &mut self.recent
    }

    /// Advances the workspace root/generation and cancels all stale Explorer ops state.
    pub(crate) fn switch_workspace(&mut self, new_root: PathBuf, new_gen: u64) {
        self.state.switch_workspace(new_root, new_gen);
        self.drag.switch_workspace(new_gen);
        self.name_input = None;
        self.pending_trash_batch.clear();
    }

    /// Dispatches one clicked context-menu action against the active fenced target.
    #[allow(
        clippy::too_many_lines,
        reason = "Flat exhaustive dispatch across 11 Explorer context-menu actions"
    )]
    pub(crate) fn execute_menu_action(
        &mut self,
        file_ops: &FileOpLifecycle,
        window: WindowId,
        action: ExplorerMenuAction,
        expected_gen: u64,
    ) -> Result<ExplorerMenuDispatch, ExplorerOpError> {
        let target = self
            .state
            .context_menu()
            .cloned()
            .ok_or(ExplorerOpError::NoActiveOperation("context menu"))?;
        let base_dir = target_parent_dir(&target.path, target.is_dir);
        match action {
            ExplorerMenuAction::NewFile => {
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::OpenNewEntryPrompt {
                    is_dir: false,
                    base_dir,
                })
            }
            ExplorerMenuAction::NewFolder => {
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::OpenNewEntryPrompt {
                    is_dir: true,
                    base_dir,
                })
            }
            ExplorerMenuAction::Rename => {
                self.begin_inline_rename(&target.path, target.is_dir, expected_gen)?;
                Ok(ExplorerMenuDispatch::RenameStarted)
            }
            ExplorerMenuAction::Trash => {
                self.pending_trash_batch.clear();
                self.state
                    .request_trash(&target.path, target.is_dir, expected_gen)?;
                Ok(ExplorerMenuDispatch::TrashConfirmationOpened)
            }
            ExplorerMenuAction::Cut => {
                self.state.stage_clipboard(
                    ExplorerClipboardMode::Cut,
                    vec![target.path],
                    expected_gen,
                )?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::ClipboardStaged(
                    ExplorerClipboardMode::Cut,
                ))
            }
            ExplorerMenuAction::Copy => {
                self.state.stage_clipboard(
                    ExplorerClipboardMode::Copy,
                    vec![target.path],
                    expected_gen,
                )?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::ClipboardStaged(
                    ExplorerClipboardMode::Copy,
                ))
            }
            ExplorerMenuAction::Paste => {
                let outcome = self.state.paste_into(file_ops, &base_dir, expected_gen)?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::PasteCompleted(outcome))
            }
            ExplorerMenuAction::Duplicate => {
                let dest =
                    batch_and_duplicate::next_duplicate_destination(file_ops.root(), &target.path)?;
                file_ops.copy(Path::new(&target.path), Path::new(&dest))?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::Duplicated(dest))
            }
            ExplorerMenuAction::CopyPath => {
                let abs = self
                    .state
                    .resolve_absolute_path(&target.path, expected_gen)?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::CopyClipboardText(
                    kode_core::format_display_path(&abs),
                ))
            }
            ExplorerMenuAction::CopyRelativePath => {
                let rel = resolve_display_rel_path(self.state.workspace_root(), &target.path);
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::CopyClipboardText(rel))
            }
            ExplorerMenuAction::CopyAsPrompt => {
                let rel = resolve_display_rel_path(self.state.workspace_root(), &target.path);
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::CopyClipboardText(format!("`{rel}`")))
            }
            ExplorerMenuAction::OpenInTerminal => {
                let abs = self.state.resolve_absolute_path(&base_dir, expected_gen)?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::OpenTerminalAt(PathBuf::from(
                    kode_core::format_display_path(&abs),
                )))
            }
            ExplorerMenuAction::RevealInFileManager => {
                let abs = self
                    .state
                    .resolve_absolute_path(&target.path, expected_gen)?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::PlatformCommand(build_reveal_command(
                    window, &abs,
                )))
            }
            ExplorerMenuAction::ShowFileHistory => {
                let path = target.path;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::ShowFileHistory(path))
            }
            ExplorerMenuAction::CompareWithBranch => {
                let path = target.path;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::CompareWithBranch(path))
            }
        }
    }

    /// Confirms the active `F2` rename and returns an optional open-document path rewrite.
    pub(crate) fn confirm_rename(
        &mut self,
        file_ops: &FileOpLifecycle,
        expected_gen: u64,
    ) -> Result<Option<PathRewrite>, ExplorerOpError> {
        self.state.confirm_rename(file_ops, expected_gen)
    }

    /// Confirms the active trash request using `kode_core::trash_path` with no fallback delete.
    pub(crate) fn confirm_trash(&mut self, expected_gen: u64) -> Result<String, ExplorerOpError> {
        self.state.confirm_trash(expected_gen)
    }
}

/// Builds a platform reveal command for an existing filesystem path without verbatim prefixes.
#[must_use]
pub(crate) fn build_reveal_command(window: WindowId, path: &Path) -> PlatformCommand {
    PlatformCommand::RevealInFileManager {
        window,
        path: kode_core::format_display_path(path),
    }
}

/// Resolves a clipboard-safe absolute display path without Windows verbatim prefixes.
///
/// Strips `\\?\` / `//?/` first so absolute Windows paths stay clean even on non-Windows hosts
/// running unit tests, and joins relative paths against the cleaned workspace root.
#[must_use]
pub(crate) fn resolve_display_abs_path(workspace_root: &Path, raw: &str) -> String {
    let cleaned = kode_core::strip_verbatim_prefix(raw);
    if is_absolute_display_path(&cleaned) || workspace_root.as_os_str().is_empty() {
        return cleaned.into_owned();
    }
    let clean_root = kode_core::format_display_path(workspace_root);
    kode_core::format_display_path(&Path::new(&clean_root).join(cleaned.as_ref()))
}

/// Resolves a clipboard-safe relative display path against `workspace_root`.
///
/// Falls back to the verbatim-stripped spelling when `raw` lies outside `workspace_root` or is
/// already relative.
#[must_use]
pub(crate) fn resolve_display_rel_path(workspace_root: &Path, raw: &str) -> String {
    if let Some(rel) = kode_core::format_relative_display_path(workspace_root, Path::new(raw))
        && !rel.is_empty()
    {
        return rel;
    }
    let cleaned = kode_core::strip_verbatim_prefix(raw);
    if is_absolute_display_path(&cleaned) {
        cleaned.into_owned()
    } else {
        cleaned.replace('\\', "/")
    }
}

/// Reports whether a verbatim-stripped path spelling is absolute on Windows or POSIX.
fn is_absolute_display_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with(r"\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

/// Returns `path` itself when it is a directory, or its parent directory when it is a file.
fn target_parent_dir(path: &str, is_dir: bool) -> String {
    if is_dir {
        return path.to_string();
    }
    path.rsplit_once('/')
        .map_or_else(String::new, |(parent, _)| parent.to_string())
}

impl super::KodeWorkbench {
    /// Toggles `path` inside the Explorer multi-selection set (`Ctrl+Click`).
    pub(crate) fn explorer_mut_toggle_select(&mut self, path: &str) {
        self.explorer.toggle_select_path(path);
    }
    /// Selects an inclusive Explorer row range from anchor to `target_path` (`Shift+Click`).
    pub(crate) fn explorer_mut_select_range(&mut self, rows: &[crate::explorer::ExplorerRow], target_path: &str) {
        self.explorer.select_range_in_rows(rows, target_path);
    }
    /// Returns deduplicated selection roots for multi-select drag, copy, cut, or delete.
    #[must_use] pub(crate) fn explorer_selection_roots(&self) -> Vec<String> { self.explorer.selection_roots() }
    /// Returns all currently selected Explorer paths.
    #[must_use] pub(crate) fn explorer_selected_paths(&self) -> Vec<String> { self.explorer.selected_paths() }
    /// Feeds committed text into Explorer Speed Search and jumps to the first matching row.
    pub(crate) fn explorer_speed_search_push(&mut self, text: &str) -> Option<String> {
        let root = PathBuf::from(self.workspace_root_str());
        self.explorer.speed_search_push(text, &root)
    }
    /// Removes one character from Speed Search, restoring expansion if emptied.
    pub(crate) fn explorer_speed_search_pop(&mut self) -> (bool, Option<String>) {
        let root = PathBuf::from(self.workspace_root_str());
        self.explorer.speed_search_pop(&root)
    }
    /// Steps to the next or previous Speed Search match.
    pub(crate) fn explorer_speed_search_step(&mut self, forward: bool) -> Option<String> {
        self.explorer.speed_search_step(forward)
    }
    /// Cancels Speed Search and restores the tree's pre-search expansion snapshot.
    pub(crate) fn explorer_speed_search_clear(&mut self) -> bool { self.explorer.speed_search_clear() }
    /// Returns read-only Speed Search state.
    #[must_use] pub(crate) const fn explorer_speed_search(&self) -> &crate::explorer::speed_search::SpeedSearchState {
        self.explorer.speed_search_state()
    }
    /// Reveals collapsed descendants matching `query` via workspace index without losing expansion.
    pub(crate) fn explorer_reveal_filter_matches(&mut self, query: &str) {
        if query.trim().is_empty() { let _ = self.explorer.speed_search_clear(); return; }
        let root = PathBuf::from(self.workspace_root_str());
        let candidates = self.explorer.index_paths_with_root(&root, 4096);
        let hits = crate::explorer::speed_search::match_speed_search_paths(&candidates, query);
        if !hits.is_empty() {
            let saved = self.explorer.expanded_dirs();
            self.explorer.speed_search_save_expanded(saved);
            let _ = self.explorer.reveal_matching_paths(&hits);
        }
    }
    /// Returns whether `path` is currently staged in the Cut clipboard.
    #[cfg(test)] #[must_use] pub(crate) fn explorer_is_cut_path(&self, path: &str) -> bool {
        self.explorer_ops().state().is_cut_path(path)
    }
    /// Returns whether `path` is a collapsed directory in the current Explorer tree.
    #[must_use] pub(crate) fn explorer_is_collapsed_dir(&self, path: &str) -> bool {
        self.explorer_projected_rows("").iter().any(|r| r.path == path && r.has_children && !r.expanded)
    }
}

#[cfg(test)]
#[path = "explorer_ops/path_hygiene_tests.rs"]
mod path_hygiene_tests;

#[cfg(test)]
#[path = "explorer_ops/explorer_ops_tests.rs"]
mod explorer_ops_tests;
