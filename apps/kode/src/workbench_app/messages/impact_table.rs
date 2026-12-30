// @author kongweiguang
#![deny(unsafe_code)]

//! Exhaustive static message-to-region mask table paired with `messages/impact.rs`.

use super::ImpactSnapshot;
use super::super::WorkbenchMsg;
use super::super::chrome_layout::W10Msg;
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::{PanelId, ShellState};

/// Exhaustive static region declaration for every `WorkbenchMsg` variant (no `_ =>`).
#[allow(
    clippy::too_many_lines,
    reason = "Exhaustive matrix matching every WorkbenchMsg variant"
)]
pub(super) fn static_message_mask(
    msg: &WorkbenchMsg,
    before: &ImpactSnapshot,
    after: &ImpactSnapshot,
) -> RegionMask {
    use WorkbenchMsg as M;
    match msg {
        M::Noop => RegionMask::NONE,
        M::ToggleLeftPanel(_) | M::ToggleLeftDock => RegionMask::ROOT.union(RegionMask::LEFT),
        M::ToggleRightPanel(_) => RegionMask::ROOT.union(RegionMask::RIGHT),
        M::ToggleBottomPanel(_) | M::ToggleBottomDock | M::ReturnToEditor => {
            RegionMask::ROOT.union(RegionMask::BOTTOM)
        }
        M::HidePanel(_) | M::RestorePanel(_) | M::MovePanel(_, _) => RegionMask::NONE,
        M::ToggleOverflow(_) => RegionMask::OVERLAY,
        M::OpenFile(_)
        | M::OpenLocation(_)
        | M::ActivateTab(_)
        | M::CloseTab(_)
        | M::NewTab
        | M::SplitEditor
        | M::SplitRight
        | M::SplitDown
        | M::CloseSplit
        | M::MoveTabToOtherPane
        | M::FocusNextPane
        | M::FocusPrevPane
        | M::TogglePreview
        | M::PreviewAction(_)
        | M::ClosePreview
        | M::TabHistoryBack
        | M::TabHistoryForward
        | M::PreviewModeSet(_)
        | M::ImageFitReset
        | M::OpenActiveAsHex
        | M::OpenCsvPreview
        | M::OpenHexPreview
        | M::OpenImagePreview
        | M::FocusSplitGroup(_) => RegionMask::EDITOR.union(RegionMask::STATUS),
        M::JumpToLine(_) => RegionMask::EDITOR
            .union(RegionMask::STATUS)
            .union(after.visible_dock_for(PanelId::Outline)),
        M::ToggleDir(_)
        | M::CollapseAllDirs
        | M::RefreshExplorer
        | M::LocateActiveFile
        | M::ToggleIgnoredFiles
        | M::ConfirmNewEntry
        | M::CancelNewEntry
        | M::OpenExplorerMenu(_)
        | M::ExplorerDrag(_)
        | M::ExplorerMenuAction(_)
        | M::ExplorerTrashConfirm
        | M::ExplorerTrashCancel
        | M::NewFile
        | M::NewFolder => after.visible_dock_for(PanelId::Project),
        M::NewTerminal | M::CloseTerminal | M::SwitchTerminalSession(_) | M::TerminalG1Action(_) => {
            after.visible_dock_for(PanelId::Terminal)
        }
        M::ToggleSearchCase
        | M::ToggleSearchWholeWord
        | M::ToggleSearchRegex
        | M::RunSearch
        | M::SearchToggleFilter
        | M::SearchToggleReplace
        | M::SearchToggleFileCollapse(_)
        | M::SearchFocusQuery
        | M::SearchFocusInclude
        | M::SearchFocusExclude
        | M::SearchFocusReplace
        | M::SearchReplaceAll
        | M::SearchOpenInEditorTab
        | M::SearchSetScope(_)
        | M::SearchTogglePreserveCase
        | M::SearchToggleIncludeIgnored
        | M::SearchConfirmReplaceAll
        | M::SearchCancelReplaceAll
        | M::SearchCollapseAll
        | M::SearchExpandAll
        | M::SearchToggleViewMode
        | M::SearchReplaceCurrent(_)
        | M::SearchReplaceFile(_)
        | M::SearchDismissHit(_)
        | M::SearchDismissFile(_) => after.visible_dock_for(PanelId::Search),
        M::FocusSearch => after
            .visible_dock_for(PanelId::Search)
            .union(RegionMask::ROOT),
        M::FocusEditor => RegionMask::EDITOR.union(RegionMask::ROOT),
        M::FocusCommit => after
            .visible_dock_for(PanelId::Commit)
            .union(RegionMask::ROOT),
        M::FocusTerminal => after
            .visible_dock_for(PanelId::Terminal)
            .union(RegionMask::ROOT),
        M::FocusGitLogFilter | M::OpenGitLog => {
            after.visible_dock_for(PanelId::Git).union(RegionMask::ROOT)
        }
        M::OpenCommit => after
            .visible_dock_for(PanelId::Commit)
            .union(RegionMask::ROOT),
        M::ToggleStageFile(_)
        | M::ToggleStageFolder(_)
        | M::ToggleCommitFolder(_)
        | M::CommitSelected
        | M::CommitAndPush
        | M::RetryPendingPush
        | M::ToggleAmend
        | M::CommitExpandAll
        | M::CommitCollapseAll
        | M::CommitRefresh
        | M::CommitStub
        | M::GroupByStatus
        | M::GroupByDir
        | M::GroupByFlat
        | M::CommitE2(_)
        | M::PromptStageRemaining
        | M::PromptUnstageAll
        | M::PromptViewHunk
        | M::PromptSaveAndStage
        | M::PromptStageDiskOnly
        | M::DismissCommitPrompt
        | M::DismissPushBanner
        | M::PushCurrentBranch
        | M::UpdateProject
        | M::DismissUpdatePrompt
        | M::CheckoutBranch(_) => RegionMask::TOPBAR
            .union(RegionMask::LEFT)
            .union(RegionMask::EDITOR)
            .union(after.visible_dock_for(PanelId::Commit))
            .union(after.visible_dock_for(PanelId::Git)),
        M::GitLog
        | M::GitConsole
        | M::GitLogSelectCommit(_)
        | M::GitLogSelectBranch(_)
        | M::GitLogSelectParent(_)
        | M::GitLogOpenCommitFile(_)
        | M::GitLogToggleDir(_) => after.visible_dock_for(PanelId::Git),
        M::ProblemsCurrent | M::ProblemsProject => after.visible_dock_for(PanelId::Problems),
        M::DiffToggleFold(_) | M::DiffJumpToHunk(_) => RegionMask::EDITOR,
        M::ResolveMergeConflict(_) => RegionMask::EDITOR
            .union(RegionMask::STATUS)
            .union(RegionMask::LEFT)
            .union(after.visible_dock_for(PanelId::Commit))
            .union(after.visible_dock_for(PanelId::Git)),
        M::DiffRevertHunk(_) | M::DiffStageHunk(_) => RegionMask::EDITOR
            .union(RegionMask::TOPBAR)
            .union(RegionMask::LEFT)
            .union(after.visible_dock_for(PanelId::Commit))
            .union(after.visible_dock_for(PanelId::Git)),
        M::TogglePopup(_)
        | M::CloseOverlays
        | M::DismissNotice
        | M::OpenTabMenu(_)
        | M::QuickOpenAcceptRow(_)
        | M::FocusBranchFilter
        | M::ToggleNewBranchInput
        | M::ConfirmNewBranch
        | M::CancelNewBranch
        | M::ToggleNewBranchCheckout
        | M::OpenQuickOpen(_)
        | M::CloseVetoCancel
        | M::CloseVetoApprove
        | M::SaveAndApproveClose
        | M::DiscardAndApproveClose
        | M::ToggleSettings
        | M::SetSettingsCategory(_)
        | M::SettingsClearSearch
        | M::SettingsFocusSearch
        | M::SettingsH3(_)
        | M::TabOverflowPrev
        | M::TabOverflowNext => RegionMask::OVERLAY,
        M::TopMenuAction(_) => RegionMask::TOPBAR.union(RegionMask::OVERLAY),
        M::WindowAction(_) => RegionMask::NONE,
        M::TabRailAction(_)
        | M::TabContextAction(_)
        | M::EditorContextAction(_)
        | M::FindToggleCase
        | M::FindToggleWholeWord
        | M::FindToggleRegex
        | M::FindToggleInSelection
        | M::FindFocusQuery
        | M::FindPrev
        | M::FindNext
        | M::FindReplaceOne
        | M::FindReplaceAll
        | M::FindClose
        | M::SaveActive
        | M::FileCopy
        | M::FileCut
        | M::FilePaste
        | M::WelcomeAction(_) => RegionMask::NONE,
        M::SetTheme(_) | M::SettingsFontSizeDec | M::SettingsFontSizeInc => {
            if before.overlay_sig != after.overlay_sig && before.theme == after.theme {
                RegionMask::OVERLAY
            } else {
                RegionMask::NONE
            }
        }
        M::SettingsToggleWordWrap
        | M::SettingsToggleLineNumbers
        | M::SettingsTabSize(_)
        | M::SettingsSetShell(_)
        | M::SettingsSetConfirmClose(_)
        | M::SettingsToggleIgnoreRules
        | M::SettingsToggleGitAutoRefresh
        | M::SettingsToggleLspEnabled
        | M::SettingsTogglePluginsAutoActivate
        | M::SettingsToggleAutoSave => {
            // Settings edits mutate draft state inside the open modal overlay (enabling Apply).
            RegionMask::OVERLAY
        }
        M::OpenFolderDialog | M::SelectRecentWorkspace(_) => RegionMask::OVERLAY,
        M::G3(cmd) => static_g3_mask(*cmd, after),
        M::W9(_) => RegionMask::NONE,
        M::W10(w10) => static_w10_mask(*w10),
        M::Statusbar(_) => RegionMask::STATUS.union(RegionMask::OVERLAY),
        M::Feedback(_) => RegionMask::OVERLAY
            .union(after.visible_dock_for(PanelId::Output))
            .union(RegionMask::ROOT),
    }
}

/// Maps every `G3Command` variant explicitly so diff navigation/layout and Git Log actions
/// re-emit only their owning regions under D6.
fn static_g3_mask(cmd: super::super::g3::G3Command, after: &ImpactSnapshot) -> RegionMask {
    use super::super::g3::G3Command as G;
    match cmd {
        G::DiffClose => RegionMask::EDITOR.union(RegionMask::ROOT),
        G::DiffLayoutSideBySide
        | G::DiffLayoutTopBottom
        | G::DiffLayoutUnified
        | G::DiffToggleIgnoreWhitespace
        | G::DiffPrevHunk
        | G::DiffNextHunk
        | G::DiffPrevFile
        | G::DiffNextFile
        | G::DiffModeIndexVsWorktree
        | G::DiffModeHeadVsIndex
        | G::DiffModeHeadVsWorktree
        | G::DiffScrollUp
        | G::DiffScrollDown
        | G::DiffPageUp
        | G::DiffPageDown
        | G::DiffToggleWordWrap
        | G::DiffToggleOptions
        | G::DiffToggleAllFolds => RegionMask::EDITOR,
        G::DiffStageActiveHunk | G::DiffRevertActiveHunk => RegionMask::EDITOR
            .union(RegionMask::TOPBAR)
            .union(RegionMask::LEFT)
            .union(after.visible_dock_for(PanelId::Commit))
            .union(after.visible_dock_for(PanelId::Git)),
        G::DiffJumpToSource => RegionMask::EDITOR.union(RegionMask::STATUS),
        G::GitLogRefresh
        | G::GitLogFetch
        | G::GitLogLocateHead
        | G::GitLogLoadMore
        | G::GitLogToggleTreeCollapse
        | G::GitLogToggleDetails
        | G::GitLogExpandAll
        | G::GitLogCollapseAll
        | G::GitLogToggleRegex
        | G::GitLogToggleCase
        | G::GitLogToggleTreeFlat
        | G::GitLogToggleFilterBar
        | G::GitLogToggleOptions
        | G::GitLogClearFilters
        | G::GitLogClearConsole
        | G::GitLogGraphScrollUp
        | G::GitLogGraphScrollDown
        | G::GitLogGraphPageUp
        | G::GitLogGraphPageDown
        | G::GitLogDetailsScrollUp
        | G::GitLogDetailsScrollDown
        | G::GitLogDetailsTabDetails
        | G::GitLogDetailsTabFiles => after.visible_dock_for(PanelId::Git),
    }
}

/// Maps every `W10Msg` variant explicitly; splitter drags invalidate only `REGION_ROOT`.
fn static_w10_mask(msg: W10Msg) -> RegionMask {
    match msg {
        W10Msg::SplitterPointerDown(_)
        | W10Msg::SplitterPointerMove(_)
        | W10Msg::SplitterPointerUp(_) => RegionMask::ROOT,
        W10Msg::OpenStripeMenu(_)
        | W10Msg::StripeMenuAction(_)
        | W10Msg::CloseStripeMenu
        | W10Msg::OpenShortcutsModal
        | W10Msg::CloseShortcutsModal
        | W10Msg::SelectKeymapPreset(_)
        | W10Msg::ResetKeymapOverrides
        | W10Msg::OpenKeyRecorder(_)
        | W10Msg::ConfirmKeyRecorder
        | W10Msg::CancelKeyRecorder
        | W10Msg::RebaseSelectRow(_)
        | W10Msg::RebaseCycleAction(_)
        | W10Msg::RebaseMoveUp(_)
        | W10Msg::RebaseMoveDown(_)
        | W10Msg::RebaseConfirm(_) => RegionMask::OVERLAY,
        W10Msg::GutterPopupOp(_) => RegionMask::EDITOR.union(RegionMask::OVERLAY),
        W10Msg::ToggleEditorFold(_) => RegionMask::EDITOR,
        W10Msg::JumpToLineTop(_) => RegionMask::EDITOR.union(RegionMask::STATUS),
        W10Msg::NodeWheel(_) => RegionMask::NONE,
        #[cfg(test)]
        W10Msg::OpenFindCard => RegionMask::EDITOR,
    }
}

/// Computes a stable editor-region signature for live Git gutter bars.
///
/// Short-circuits to `0` when no snapshot or hunks exist so unmodified files add zero churn, while
/// ensuring newly computed, updated, or cleared bars always invalidate `REGION_EDITOR`.
pub(super) fn git_gutter_signature(shell: &ShellState) -> u64 {
    let Some(snap) = shell.w6.git_gutter.as_ref() else {
        return 0;
    };
    let hunks = snap.hunks();
    if hunks.is_empty() {
        return 0;
    }
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    if let Some(path) = shell.w6.git_gutter_path.as_deref() {
        for &b in path.as_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3_u64);
        }
    }
    hash = hash.rotate_left(7) ^ (hunks.len() as u64);
    for hunk in hunks {
        hash = hash.rotate_left(11) ^ hunk.start_line;
        hash = hash.rotate_left(13) ^ hunk.end_line;
        hash = hash.rotate_left(5) ^ (hunk.status as u64);
        hash ^= ((hunk.removed_lines.len() as u64) << 16) ^ ((hunk.added_lines.len() as u64) << 32);
    }
    if hash == 0 { 1 } else { hash }
}

/// Computes a stable editor-region signature for the inline Git gutter hunk popover.
///
/// Returns `0` whenever the popover is closed.
pub(super) fn gutter_popup_signature(shell: &ShellState) -> u64 {
    let Some(idx) = shell.w6.gutter_popup_hunk else {
        return 0;
    };
    let mut sig = (1_u64 << 63) ^ (idx as u64).wrapping_add(1);
    if let Some(snap) = shell.w6.git_gutter.as_ref() {
        sig = sig.rotate_left(7) ^ (snap.hunks().len() as u64);
        if let Some(hunk) = snap.hunks().get(idx) {
            sig = sig.rotate_left(11) ^ hunk.start_line;
            sig = sig.rotate_left(13) ^ hunk.end_line;
            sig ^= (hunk.status as u64) << 40;
        }
    }
    sig
}

/// Computes a stable left-region signature for Explorer drag hover and validity flags.
pub(super) fn explorer_drag_signature(shell: &ShellState) -> u64 {
    let flags = crate::workbench_app::emit::project::explorer::drag_impact_hash();
    let Some(hover) = shell.w6.explorer_drag_hover.as_deref() else {
        return flags << 48;
    };
    (flags << 48) ^ (1_u64 << 52) ^ super::hash_bytes(hover.as_bytes()).rotate_left(13)
}

/// Computes an `O(1)` editor-region signature for the Find Bar and its overview ruler matches.
pub(super) fn find_bar_signature(shell: &ShellState) -> u64 {
    let find = &shell.w6.find_replace;
    let first = find.match_lines.first().copied().unwrap_or(0);
    let last = find.match_lines.last().copied().unwrap_or(0);
    let view = find.match_view_raw.unwrap_or(0);
    let visible = (find.open || shell.w6.find_open)
        && !(shell.w6.quick_open.open || shell.settings_open);
    super::hash_bytes(find.query.as_bytes())
        ^ super::hash_bytes(find.replacement.as_bytes()).rotate_left(11)
        ^ (find.match_lines.len() as u64).rotate_left(23)
        ^ first.rotate_left(31)
        ^ last.rotate_left(47)
        ^ view.rotate_left(53)
        ^ (u64::from(find.open) << 40)
        ^ (u64::from(find.replace_open) << 41)
        ^ (u64::from(visible) << 42)
}
