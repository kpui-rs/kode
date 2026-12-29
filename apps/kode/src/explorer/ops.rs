// @author kongweiguang

//! Explorer right-click context menu descriptors, fenced file-op state machine, and safe trash.

mod clipboard;
mod drag_drop;
mod menu;
mod selection_roots;

use std::fmt;
use std::path::{Path, PathBuf};

use kode_core::trash_path;
use kode_core::workspace::{FileOpError, FileOpLifecycle, validate_relative_path};
use kpui::TrashOutcome;

use self::clipboard::execute_paste;
#[allow(
    unused_imports,
    reason = "Integration Owner wires Explorer context menu descriptors into workbench_app."
)]
pub(crate) use self::clipboard::{
    ExplorerClipboard, ExplorerClipboardMode, ExplorerPasteOutcome, PathRewrite,
};
#[allow(
    unused_imports,
    reason = "Integration Owner wires Explorer context menu descriptors into workbench_app."
)]
pub(crate) use self::menu::{EXPLORER_CONTEXT_MENU, ExplorerMenuAction, ExplorerMenuDescriptor};
#[allow(
    unused_imports,
    reason = "Phase 5b Explorer drag-and-drop move state machine wired after Phase 4/5a exit."
)]
pub(crate) use self::drag_drop::{
    DRAG_THRESHOLD_PX, DragDropOutcome, DragTickOutcome, DropRejectReason, DropValidation,
    EXPLORER_DRAG_EXPAND_DELAY, ExplorerDragState, PlannedDragMove,
};
#[cfg(test)]
pub(crate) use self::selection_roots::next_copy_destination;
pub(crate) use self::selection_roots::{is_same_or_descendant, selection_roots};

/// Active right-click target fenced to the workspace generation that opened it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContextMenuTarget {
    pub(crate) path: String,
    pub(crate) is_dir: bool,
    pub(crate) workspace_gen: u64,
}

/// Active inline `F2` rename session fenced to a workspace generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InlineRenameState {
    pub(crate) target_path: String,
    pub(crate) original_name: String,
    pub(crate) draft_name: String,
    pub(crate) workspace_gen: u64,
    pub(crate) error: Option<String>,
}

/// Planned rename operation capturing whether a case-insensitive two-step temp hop is needed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RenamePlan {
    pub(crate) old_path: String,
    pub(crate) new_path: String,
    pub(crate) two_step_temp: bool,
    pub(crate) temp_path: Option<String>,
}

/// Pending trash confirmation dialog state fenced to a workspace generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrashConfirmation {
    pub(crate) target_path: String,
    pub(crate) is_dir: bool,
    pub(crate) workspace_gen: u64,
}

/// Failures produced by Explorer right-click and keyboard file-operation transitions.
#[derive(Debug)]
pub(crate) enum ExplorerOpError {
    StaleWorkspaceGeneration { expected: u64, actual: u64 },
    InvalidPath(String),
    RootProtected,
    NoActiveOperation(&'static str),
    Collision(String),
    TrashFailed { path: String, outcome: TrashOutcome },
    FileOp(FileOpError),
}

impl fmt::Display for ExplorerOpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StaleWorkspaceGeneration { expected, actual } => {
                write!(
                    f,
                    "workspace changed during file operation (expected gen {expected}, current {actual})"
                )
            }
            Self::InvalidPath(reason) => write!(f, "invalid explorer path: {reason}"),
            Self::RootProtected => f.write_str("workspace root cannot be renamed or deleted"),
            Self::NoActiveOperation(name) => write!(f, "no active {name} operation"),
            Self::Collision(path) => write!(f, "destination already exists: {path}"),
            Self::TrashFailed { path, outcome } => {
                write!(f, "failed to move '{path}' to trash: {outcome}")
            }
            Self::FileOp(error) => write!(f, "file operation failed: {error}"),
        }
    }
}

impl std::error::Error for ExplorerOpError {}

impl From<FileOpError> for ExplorerOpError {
    fn from(error: FileOpError) -> Self {
        Self::FileOp(error)
    }
}

/// State machine coordinating Explorer context menu, `F2` rename, trash confirm, and clipboard.
#[derive(Clone, Debug)]
pub(crate) struct ExplorerOpsState {
    workspace_root: PathBuf,
    workspace_gen: u64,
    context_menu: Option<ContextMenuTarget>,
    rename: Option<InlineRenameState>,
    trash_confirm: Option<TrashConfirmation>,
    clipboard: ExplorerClipboard,
}

impl ExplorerOpsState {
    /// Initializes state bound to `workspace_root` at generation `workspace_gen`.
    #[must_use]
    pub(crate) fn new(workspace_root: PathBuf, workspace_gen: u64) -> Self {
        Self {
            workspace_root,
            workspace_gen,
            context_menu: None,
            rename: None,
            trash_confirm: None,
            clipboard: ExplorerClipboard::default(),
        }
    }

    /// Returns the current workspace generation token.
    #[must_use]
    pub(crate) const fn workspace_gen(&self) -> u64 {
        self.workspace_gen
    }

    /// Advances the workspace root and generation, cancelling stale overlays and clipboard entries.
    pub(crate) fn switch_workspace(&mut self, new_root: PathBuf, new_gen: u64) {
        self.workspace_root = new_root;
        self.workspace_gen = new_gen;
        self.context_menu = None;
        self.rename = None;
        self.trash_confirm = None;
        self.clipboard.clear();
    }

    /// Opens the Explorer context menu for `path` fenced to the current generation.
    pub(crate) fn open_context_menu(
        &mut self,
        path: &str,
        is_dir: bool,
        expected_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.check_gen(expected_gen)?;
        let normalized = normalize_rel_allow_root(path)?;
        self.context_menu = Some(ContextMenuTarget {
            path: normalized,
            is_dir,
            workspace_gen: self.workspace_gen,
        });
        Ok(())
    }

    /// Returns the workspace root bound to this Explorer controller.
    #[must_use]
    pub(crate) fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// Closes any open Explorer context menu without modifying other dialogs.
    pub(crate) fn close_context_menu(&mut self) {
        self.context_menu = None;
    }

    /// Returns the active context menu target if still valid for the current generation.
    #[must_use]
    pub(crate) fn context_menu(&self) -> Option<&ContextMenuTarget> {
        self.context_menu
            .as_ref()
            .filter(|target| target.workspace_gen == self.workspace_gen)
    }

    /// Starts inline `F2` rename for a non-root workspace-relative path.
    pub(crate) fn begin_rename(
        &mut self,
        target_path: &str,
        expected_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.check_gen(expected_gen)?;
        let normalized = normalize_non_root_rel(target_path)?;
        let name = normalized
            .rsplit_once('/')
            .map_or(normalized.as_str(), |(_, leaf)| leaf)
            .to_string();
        self.context_menu = None;
        self.trash_confirm = None;
        self.rename = Some(InlineRenameState {
            target_path: normalized,
            original_name: name.clone(),
            draft_name: name,
            workspace_gen: self.workspace_gen,
            error: None,
        });
        Ok(())
    }

    /// Updates the active inline rename draft name.
    pub(crate) fn update_rename_draft(&mut self, draft: String) {
        if let Some(rename) = &mut self.rename {
            rename.draft_name = draft;
            rename.error = None;
        }
    }

    /// Cancels the active inline rename session.
    pub(crate) fn cancel_rename(&mut self) {
        self.rename = None;
    }

    /// Returns the active inline rename session when present.
    #[must_use]
    pub(crate) const fn rename_state(&self) -> Option<&InlineRenameState> {
        self.rename.as_ref()
    }

    /// Validates and executes the active inline rename, returning a rewrite hook on change.
    pub(crate) fn confirm_rename(
        &mut self,
        file_ops: &FileOpLifecycle,
        expected_gen: u64,
    ) -> Result<Option<PathRewrite>, ExplorerOpError> {
        self.check_gen(expected_gen)?;
        let session = self
            .rename
            .clone()
            .ok_or(ExplorerOpError::NoActiveOperation("rename"))?;
        self.check_gen(session.workspace_gen)?;

        let plan = plan_rename(
            &self.workspace_root,
            &session.target_path,
            &session.draft_name,
        )?;
        if plan.old_path == plan.new_path {
            self.rename = None;
            return Ok(None);
        }
        if let Err(error) = file_ops.rename(Path::new(&plan.old_path), Path::new(&plan.new_path)) {
            if let Some(active) = &mut self.rename {
                active.error = Some(error.to_string());
            }
            return Err(ExplorerOpError::FileOp(error));
        }
        self.rename = None;
        Ok(Some(PathRewrite {
            old_path: plan.old_path,
            new_path: plan.new_path,
        }))
    }

    /// Opens a trash confirmation dialog for a non-root workspace-relative path.
    pub(crate) fn request_trash(
        &mut self,
        target_path: &str,
        is_dir: bool,
        expected_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.check_gen(expected_gen)?;
        let normalized = normalize_non_root_rel(target_path)?;
        self.context_menu = None;
        self.rename = None;
        self.trash_confirm = Some(TrashConfirmation {
            target_path: normalized,
            is_dir,
            workspace_gen: self.workspace_gen,
        });
        Ok(())
    }

    /// Cancels any pending trash confirmation.
    pub(crate) fn cancel_trash(&mut self) {
        self.trash_confirm = None;
    }

    /// Returns the pending trash confirmation dialog, if any.
    #[must_use]
    pub(crate) const fn trash_confirmation(&self) -> Option<&TrashConfirmation> {
        self.trash_confirm.as_ref()
    }

    /// Moves the pending target to the OS trash using `kode_core::trash_path` without fallback delete.
    pub(crate) fn confirm_trash(&mut self, expected_gen: u64) -> Result<String, ExplorerOpError> {
        self.confirm_trash_with(expected_gen, trash_path)
    }

    /// Moves the pending target through an injectable trash function.
    ///
    /// Never performs a permanent hard-delete if the trash operation fails or is uncertain.
    pub(crate) fn confirm_trash_with<F>(
        &mut self,
        expected_gen: u64,
        trash_fn: F,
    ) -> Result<String, ExplorerOpError>
    where
        F: FnOnce(&Path) -> TrashOutcome,
    {
        self.check_gen(expected_gen)?;
        let confirmation = self
            .trash_confirm
            .clone()
            .ok_or(ExplorerOpError::NoActiveOperation("trash"))?;
        self.check_gen(confirmation.workspace_gen)?;
        let abs = resolve_canonical_contained(&self.workspace_root, &confirmation.target_path)?;
        let outcome = trash_fn(&abs);
        if outcome != TrashOutcome::Trashed {
            return Err(ExplorerOpError::TrashFailed {
                path: confirmation.target_path,
                outcome,
            });
        }
        self.trash_confirm = None;
        Ok(confirmation.target_path)
    }

    /// Stages paths for Cut or Copy under `expected_gen`.
    pub(crate) fn stage_clipboard(
        &mut self,
        mode: ExplorerClipboardMode,
        paths: Vec<String>,
        expected_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.check_gen(expected_gen)?;
        self.clipboard.stage(mode, paths, self.workspace_gen)
    }

    /// Returns true if `path` is currently staged in the active Cut clipboard.
    #[must_use]
    pub(crate) fn is_cut_path(&self, path: &str) -> bool {
        self.clipboard.mode(self.workspace_gen) == Some(ExplorerClipboardMode::Cut)
            && self
                .clipboard
                .sources(self.workspace_gen)
                .iter()
                .any(|src| is_same_or_descendant(src, path))
    }

    /// Returns read-only access to the internal clipboard.
    #[must_use]
    pub(crate) const fn clipboard(&self) -> &ExplorerClipboard {
        &self.clipboard
    }

    /// Pastes staged Cut/Copy entries into `dest_dir` with collision, recursion, and gen guards.
    pub(crate) fn paste_into(
        &mut self,
        file_ops: &FileOpLifecycle,
        dest_dir: &str,
        expected_gen: u64,
    ) -> Result<ExplorerPasteOutcome, ExplorerOpError> {
        self.check_gen(expected_gen)?;
        let Some(mode) = self.clipboard.mode(self.workspace_gen) else {
            return Ok(ExplorerPasteOutcome::default());
        };
        let clean_dest = normalize_rel_allow_root(dest_dir)?;
        let sources = self.clipboard.sources(self.workspace_gen).to_vec();
        let outcome = execute_paste(file_ops, mode, &sources, &clean_dest)?;
        if mode == ExplorerClipboardMode::Cut && outcome.conflicts.is_empty() {
            self.clipboard.clear();
        }
        Ok(outcome)
    }

    /// Returns the absolute filesystem path for `CopyPath` or `RevealInFileManager`.
    pub(crate) fn resolve_absolute_path(
        &self,
        relative: &str,
        expected_gen: u64,
    ) -> Result<PathBuf, ExplorerOpError> {
        self.check_gen(expected_gen)?;
        let normalized = normalize_rel_allow_root(relative)?;
        if normalized.is_empty() {
            return Ok(self.workspace_root.clone());
        }
        resolve_canonical_contained(&self.workspace_root, &normalized)
    }

    fn check_gen(&self, expected_gen: u64) -> Result<(), ExplorerOpError> {
        if expected_gen != self.workspace_gen {
            return Err(ExplorerOpError::StaleWorkspaceGeneration {
                expected: expected_gen,
                actual: self.workspace_gen,
            });
        }
        Ok(())
    }
}

/// Computes a validated rename plan and marks ASCII case-only renames for two-step temp staging.
pub(crate) fn plan_rename(
    workspace_root: &Path,
    old_relative: &str,
    new_name: &str,
) -> Result<RenamePlan, ExplorerOpError> {
    let old_path = normalize_non_root_rel(old_relative)?;
    let trimmed = new_name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
        return Err(ExplorerOpError::InvalidPath(
            "rename target must be a single valid filename".to_string(),
        ));
    }
    let parent = old_path.rsplit_once('/').map(|(p, _)| p);
    let new_path = match parent {
        Some(dir) => format!("{dir}/{trimmed}"),
        None => trimmed.to_string(),
    };
    let old_leaf = old_path
        .rsplit_once('/')
        .map_or(old_path.as_str(), |(_, l)| l);
    let two_step_temp = old_leaf != trimmed && old_leaf.eq_ignore_ascii_case(trimmed);
    if !two_step_temp && old_path != new_path && workspace_root.join(&new_path).exists() {
        return Err(ExplorerOpError::Collision(new_path));
    }
    let temp_path = two_step_temp.then(|| {
        let temp_name = format!(".kode-rename-tmp-{trimmed}");
        match parent {
            Some(dir) => format!("{dir}/{temp_name}"),
            None => temp_name,
        }
    });
    Ok(RenamePlan {
        old_path,
        new_path,
        two_step_temp,
        temp_path,
    })
}

/// Normalizes a relative path while allowing the empty workspace root `""`.
fn normalize_rel_allow_root(raw: &str) -> Result<String, ExplorerOpError> {
    let trimmed = raw.trim().replace('\\', "/");
    let stripped = trimmed.trim_matches('/');
    if stripped.is_empty() {
        return Ok(String::new());
    }
    validate_relative_path(Path::new(stripped))
        .map_err(|error| ExplorerOpError::InvalidPath(error.to_string()))?;
    Ok(stripped.to_string())
}

/// Normalizes a non-root relative path, rejecting empty root references and traversal.
pub(super) fn normalize_non_root_rel(raw: &str) -> Result<String, ExplorerOpError> {
    let normalized = normalize_rel_allow_root(raw)?;
    if normalized.is_empty() {
        return Err(ExplorerOpError::RootProtected);
    }
    Ok(normalized)
}

/// Resolves `relative` beneath `workspace_root` and rejects canonical escape outside the root.
pub(super) fn resolve_canonical_contained(
    workspace_root: &Path,
    relative: &str,
) -> Result<PathBuf, ExplorerOpError> {
    let canonical_root =
        std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let joined = canonical_root.join(relative);
    let canonical_target = std::fs::canonicalize(&joined)
        .map_err(|error| ExplorerOpError::InvalidPath(error.to_string()))?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err(ExplorerOpError::InvalidPath(
            "path escapes workspace root".to_string(),
        ));
    }
    Ok(canonical_target)
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
