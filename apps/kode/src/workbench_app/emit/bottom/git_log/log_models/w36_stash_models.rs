// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 36 Git Stash / Unstash modal view-model types shared by controller and overlays.

use std::path::PathBuf;

use kode_git::StashEntry;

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
}
