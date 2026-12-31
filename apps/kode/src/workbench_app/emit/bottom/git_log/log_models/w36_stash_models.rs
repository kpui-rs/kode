// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 36 Git Stash / Unstash modal view-model types shared by controller and overlays.

use std::path::PathBuf;

use kode_git::StashEntry;

/// Per-file stat summary extracted from a selected stash entry's diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StashPreviewFile {
    pub(crate) path: String,
    pub(crate) added: usize,
    pub(crate) deleted: usize,
    pub(crate) is_binary: bool,
    pub(crate) is_new: bool,
    pub(crate) is_deleted: bool,
}

/// Asynchronous live diff-stat preview state for the currently selected stash entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StashPreviewState {
    Idle,
    Loading {
        selector: String,
    },
    Loaded {
        selector: String,
        files: Vec<StashPreviewFile>,
        total_added: usize,
        total_deleted: usize,
        snippet_lines: Vec<String>,
        truncated_files: usize,
    },
    Failed {
        selector: String,
        message: String,
    },
}

/// Active mode of the unified centered Stash / Unstash modal dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StashDialogMode {
    /// Save local working-tree changes into a new stash entry.
    Push {
        message: String,
        include_untracked: bool,
        error: Option<String>,
    },
    /// Inspect and apply, pop, or drop saved stash entries.
    Unstash {
        entries: Vec<StashEntry>,
        selected_index: usize,
        error: Option<String>,
        preview: StashPreviewState,
        preview_req_gen: u64,
        confirm_drop_selector: Option<String>,
    },
}

/// Persistent state for the centered Git Stash / Unstash floating modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StashModalState {
    pub(crate) repo_root: PathBuf,
    pub(crate) repo_name: String,
    pub(crate) mode: StashDialogMode,
}

impl StashModalState {
    /// Builds a fresh Stash Changes modal targeting `repo_root`.
    #[must_use]
    pub(crate) fn new_push(repo_root: PathBuf, repo_name: String) -> Self {
        Self {
            repo_root,
            repo_name,
            mode: StashDialogMode::Push {
                message: String::new(),
                include_untracked: true,
                error: None,
            },
        }
    }

    /// Builds an Unstash Changes modal initialized with `entries`.
    #[must_use]
    pub(crate) fn new_unstash(
        repo_root: PathBuf,
        repo_name: String,
        entries: Vec<StashEntry>,
    ) -> Self {
        Self {
            repo_root,
            repo_name,
            mode: StashDialogMode::Unstash {
                entries,
                selected_index: 0,
                error: None,
                preview: StashPreviewState::Idle,
                preview_req_gen: 0,
                confirm_drop_selector: None,
            },
        }
    }

    /// Returns the currently selected stash entry when in `Unstash` mode.
    #[must_use]
    pub(crate) fn selected_entry(&self) -> Option<&StashEntry> {
        match &self.mode {
            StashDialogMode::Unstash {
                entries,
                selected_index,
                ..
            } => entries.get(*selected_index),
            StashDialogMode::Push { .. } => None,
        }
    }

    /// Returns whether inline destructive drop confirmation is armed for `selector`.
    #[must_use]
    pub(crate) fn is_confirming_drop(&self, selector: &str) -> bool {
        match &self.mode {
            StashDialogMode::Unstash {
                confirm_drop_selector,
                ..
            } => confirm_drop_selector.as_deref() == Some(selector),
            StashDialogMode::Push { .. } => false,
        }
    }

    /// Returns the active preview state when in `Unstash` mode.
    #[must_use]
    #[cfg(test)]
    pub(crate) const fn preview_state(&self) -> Option<&StashPreviewState> {
        match &self.mode {
            StashDialogMode::Unstash { preview, .. } => Some(preview),
            StashDialogMode::Push { .. } => None,
        }
    }
}
