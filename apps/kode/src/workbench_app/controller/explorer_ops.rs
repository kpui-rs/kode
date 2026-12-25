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

pub(crate) use crate::explorer::ops::{
    DragDropOutcome, DropRejectReason, ExplorerClipboardMode, ExplorerDragState,
    ExplorerMenuAction, ExplorerOpError, ExplorerOpsState, ExplorerPasteOutcome, PathRewrite,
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
    CopyClipboardText(String),
    OpenTerminalAt(PathBuf),
    PlatformCommand(PlatformCommand),
}

/// Controller-scoped wrapper coordinating `ExplorerOpsState` with `FileOpLifecycle`.
#[derive(Clone, Debug)]
pub(crate) struct ExplorerOpsController {
    state: ExplorerOpsState,
    drag: ExplorerDragState,
    recent: RecentProjectsService,
}

impl ExplorerOpsController {
    /// Creates a new controller adapter bound to `workspace_root` and initial `workspace_gen`.
    #[must_use]
    pub(crate) fn new(workspace_root: PathBuf, workspace_gen: u64) -> Self {
        Self {
            state: ExplorerOpsState::new(workspace_root, workspace_gen),
            drag: ExplorerDragState::new(),
            recent: RecentProjectsService::in_memory(),
        }
    }

    /// Creates a controller adapter backed by a persistent recent-workspaces JSON store.
    #[must_use]
    pub(crate) fn with_recent_store(
        workspace_root: PathBuf,
        workspace_gen: u64,
        recent_store_path: PathBuf,
    ) -> Self {
        Self {
            state: ExplorerOpsState::new(workspace_root, workspace_gen),
            drag: ExplorerDragState::new(),
            recent: RecentProjectsService::load_or_default(recent_store_path),
        }
    }

    /// Starts a generation-fenced drag-and-drop move session for Explorer rows.
    #[allow(dead_code, reason = "Invoked by Explorer row pointer-drag handlers")]
    pub(crate) fn begin_drag(
        &mut self,
        sources: Vec<String>,
        workspace_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.drag.begin_drag(sources, workspace_gen)
    }

    /// Updates the hovered destination directory during an active drag-and-drop session.
    #[allow(dead_code, reason = "Invoked by Explorer row pointer-drag handlers")]
    pub(crate) fn hover_drop_target(&mut self, target_dir: Option<String>) {
        self.drag.update_hover(target_dir);
    }

    /// Cancels any active drag-and-drop session cleanly.
    #[allow(dead_code, reason = "Invoked by Escape/pointer-cancel handlers")]
    pub(crate) fn cancel_drag(&mut self) {
        self.drag.cancel_drag();
    }

    /// Commits a validated drag-and-drop move batch, returning open-document path rewrites.
    #[allow(dead_code, reason = "Invoked by Explorer drop handlers")]
    pub(crate) fn commit_drop(
        &mut self,
        file_ops: &FileOpLifecycle,
        target_dir: &str,
        expected_gen: u64,
    ) -> Result<DragDropOutcome, DropRejectReason> {
        self.drag.commit_drop(file_ops, target_dir, expected_gen)
    }

    /// Returns the currently hovered drop directory during an active Explorer drag.
    #[allow(dead_code, reason = "Consumed by Explorer tree drop-target highlight")]
    #[must_use]
    pub(crate) fn drag_hover_dir(&self) -> Option<&str> {
        self.drag.hover_dir()
    }

    /// Returns mutable access to the underlying Explorer ops state machine.
    pub(crate) fn state_mut(&mut self) -> &mut ExplorerOpsState {
        &mut self.state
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
                self.state.begin_rename(&target.path, expected_gen)?;
                Ok(ExplorerMenuDispatch::RenameStarted)
            }
            ExplorerMenuAction::Trash => {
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
            ExplorerMenuAction::CopyPath => {
                let abs = self
                    .state
                    .resolve_absolute_path(&target.path, expected_gen)?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::CopyClipboardText(
                    abs.to_string_lossy().into_owned(),
                ))
            }
            ExplorerMenuAction::CopyRelativePath => {
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::CopyClipboardText(target.path))
            }
            ExplorerMenuAction::CopyAsPrompt => {
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::CopyClipboardText(format!(
                    "`{}`",
                    target.path
                )))
            }
            ExplorerMenuAction::OpenInTerminal => {
                let abs = self.state.resolve_absolute_path(&base_dir, expected_gen)?;
                self.state.close_context_menu();
                Ok(ExplorerMenuDispatch::OpenTerminalAt(abs))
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

/// Builds a platform reveal command for an existing filesystem path.
#[must_use]
pub(crate) fn build_reveal_command(window: WindowId, path: &Path) -> PlatformCommand {
    PlatformCommand::RevealInFileManager {
        window,
        path: path.to_string_lossy().into_owned(),
    }
}

/// Returns `path` itself when it is a directory, or its parent directory when it is a file.
fn target_parent_dir(path: &str, is_dir: bool) -> String {
    if is_dir {
        return path.to_string();
    }
    path.rsplit_once('/')
        .map_or_else(String::new, |(parent, _)| parent.to_string())
}
