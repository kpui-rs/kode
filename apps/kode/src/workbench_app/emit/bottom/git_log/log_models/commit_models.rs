// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 25 Git Log models: grouped commit context menu actions, unified Reset Current Branch
//! modal modes, and `Edit Commit Message…` (`F2`) reword prompt state.

use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_git::CommitHandle;

use crate::workbench_app::i18n::{tr, tr_args};

/// Reset strategy offered inside the unified `Reset Current Branch to Here…` modal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum ResetMode {
    /// Moves HEAD and keeps all differences staged in the index.
    Soft,
    /// Moves HEAD and unstages differences while keeping working-tree files.
    #[default]
    Mixed,
    /// Moves HEAD and discards tracked uncommitted changes (backup ref created first).
    Hard,
    /// Moves HEAD while preserving uncommitted local changes that do not conflict.
    Keep,
}

impl ResetMode {
    /// Display order matching the unified Reset modal radio group.
    pub(crate) const ALL: [Self; 4] = [Self::Soft, Self::Mixed, Self::Hard, Self::Keep];

    /// Returns the localized short label for this reset strategy.
    pub(crate) fn label(self) -> String {
        match self {
            Self::Soft => tr("git-w25-reset-mode-soft"),
            Self::Mixed => tr("git-w25-reset-mode-mixed"),
            Self::Hard => tr("git-w25-reset-mode-hard"),
            Self::Keep => tr("git-w25-reset-mode-keep"),
        }
    }

    /// Returns the concise 1-line localized explanation shown beside the radio option.
    pub(crate) fn description(self) -> String {
        match self {
            Self::Soft => tr("git-w25-reset-mode-soft-desc"),
            Self::Mixed => tr("git-w25-reset-mode-mixed-desc"),
            Self::Hard => tr("git-w25-reset-mode-hard-desc"),
            Self::Keep => tr("git-w25-reset-mode-keep-desc"),
        }
    }

    /// Returns the exact `git reset` CLI mode flag.
    pub(crate) const fn flag(self) -> &'static str {
        match self {
            Self::Soft => "--soft",
            Self::Mixed => "--mixed",
            Self::Hard => "--hard",
            Self::Keep => "--keep",
        }
    }

    /// Returns `true` when selecting this mode discards uncommitted tracked changes.
    pub(crate) const fn is_destructive(self) -> bool {
        matches!(self, Self::Hard)
    }

    /// Encodes this mode into a compact route payload.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::Soft => 0,
            Self::Mixed => 1,
            Self::Hard => 2,
            Self::Keep => 3,
        }
    }

    /// Decodes a compact route payload back into a typed `ResetMode`.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Soft),
            1 => Some(Self::Mixed),
            2 => Some(Self::Hard),
            3 => Some(Self::Keep),
            _ => None,
        }
    }
}

/// Active state for the unified `Reset Current Branch to Here…` floating modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResetBranchModalState {
    pub(crate) target_oid: String,
    pub(crate) short_oid: String,
    pub(crate) subject: String,
    pub(crate) branch_name: String,
    pub(crate) repo_name: String,
    pub(crate) repo_root: PathBuf,
    pub(crate) repo_gen: u64,
    pub(crate) mode: ResetMode,
    pub(crate) affected_paths: Vec<String>,
    pub(crate) untracked_paths: Vec<String>,
    pub(crate) backup_note: String,
}

/// Active state for the `Edit Commit Message…` (`F2`) reword modal on `HEAD`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RewordPromptState {
    pub(crate) target_oid: String,
    pub(crate) short_oid: String,
    pub(crate) repo_root: PathBuf,
    pub(crate) repo_gen: u64,
    pub(crate) input: String,
    pub(crate) error: Option<String>,
}

/// Typed action offered by the grouped Commit row right-click context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CommitMenuAction {
    CopyRevision,
    CreatePatch,
    CherryPick,
    CheckoutRevision,
    CompareWithLocal,
    ResetBranch,
    RevertCommit,
    UndoCommit,
    EditCommitMessage,
    NewBranch,
    NewTag,
    GoToChild,
    GoToParent,
}

impl CommitMenuAction {
    /// Grouped display layout separated by horizontal dividers in the commit context menu.
    pub(crate) const GROUPS: &'static [&'static [Self]] = &[
        &[Self::CopyRevision, Self::CreatePatch, Self::CherryPick],
        &[Self::CheckoutRevision, Self::CompareWithLocal],
        &[Self::ResetBranch, Self::RevertCommit, Self::UndoCommit],
        &[Self::EditCommitMessage],
        &[Self::NewBranch, Self::NewTag],
        &[Self::GoToChild, Self::GoToParent],
    ];

    /// Canonical flat order matching `raw()` route payload indices.
    pub(crate) const ALL: [Self; 13] = [
        Self::CopyRevision,
        Self::CreatePatch,
        Self::CherryPick,
        Self::CheckoutRevision,
        Self::CompareWithLocal,
        Self::ResetBranch,
        Self::RevertCommit,
        Self::UndoCommit,
        Self::EditCommitMessage,
        Self::NewBranch,
        Self::NewTag,
        Self::GoToChild,
        Self::GoToParent,
    ];

    /// Returns the localized menu item label.
    pub(crate) fn label(self) -> String {
        match self {
            Self::CopyRevision => tr("git-w25-menu-copy-revision"),
            Self::CreatePatch => tr("git-w25-menu-create-patch"),
            Self::CherryPick => tr("git-w25-menu-cherry-pick"),
            Self::CheckoutRevision => tr("git-w25-menu-checkout-revision"),
            Self::CompareWithLocal => tr("git-w25-menu-compare-local"),
            Self::ResetBranch => tr("git-w25-menu-reset-branch"),
            Self::RevertCommit => tr("git-w25-menu-revert"),
            Self::UndoCommit => tr("git-w25-menu-undo-commit"),
            Self::EditCommitMessage => tr("git-w25-menu-edit-message"),
            Self::NewBranch => tr("git-w25-menu-new-branch"),
            Self::NewTag => tr("git-w25-menu-new-tag"),
            Self::GoToChild => tr("git-w25-menu-go-child"),
            Self::GoToParent => tr("git-w25-menu-go-parent"),
        }
    }

    /// Returns the localized menu item label parameterized with the target commit's short OID.
    pub(crate) fn label_for(self, short_oid: &str) -> String {
        if matches!(self, Self::CheckoutRevision) && !short_oid.is_empty() {
            return tr_args(
                "git-w25-menu-checkout-revision-short",
                &[("short", ArgValue::Str(short_oid))],
            );
        }
        self.label()
    }

    /// Returns the right-aligned keyboard shortcut hint shown on the menu item row.
    pub(crate) const fn shortcut(self) -> &'static str {
        match self {
            Self::CopyRevision => "Ctrl+Alt+Shift+C",
            Self::EditCommitMessage => "F2",
            Self::NewBranch => "Ctrl+Alt+N",
            Self::GoToChild => "Left",
            Self::GoToParent => "Right",
            _ => "",
        }
    }

    /// Encodes this menu action as a compact route payload matching `ALL` index order.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::CopyRevision => 0,
            Self::CreatePatch => 1,
            Self::CherryPick => 2,
            Self::CheckoutRevision => 3,
            Self::CompareWithLocal => 4,
            Self::ResetBranch => 5,
            Self::RevertCommit => 6,
            Self::UndoCommit => 7,
            Self::EditCommitMessage => 8,
            Self::NewBranch => 9,
            Self::NewTag => 10,
            Self::GoToChild => 11,
            Self::GoToParent => 12,
        }
    }
}

/// Active right-click context menu anchored to one validated commit row and `repo_gen`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommitContextMenuState {
    pub(crate) handle: CommitHandle,
    pub(crate) oid: String,
    pub(crate) short_oid: String,
    pub(crate) subject: String,
    pub(crate) repo_gen: u64,
    pub(crate) is_head: bool,
    pub(crate) has_parent: bool,
    pub(crate) has_child: bool,
    pub(crate) can_undo: bool,
    pub(crate) can_edit_message: bool,
    pub(crate) repo_name: String,
    pub(crate) repo_root: PathBuf,
}

impl CommitContextMenuState {
    /// Returns whether `action` is currently eligible for this commit row.
    pub(crate) const fn is_action_enabled(&self, action: CommitMenuAction) -> bool {
        match action {
            CommitMenuAction::UndoCommit => self.can_undo,
            CommitMenuAction::EditCommitMessage => self.can_edit_message,
            CommitMenuAction::GoToChild => self.has_child,
            CommitMenuAction::GoToParent => self.has_parent,
            _ => true,
        }
    }
}
