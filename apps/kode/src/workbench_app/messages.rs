// @author kongweiguang
#![deny(unsafe_code)]

//! Typed workbench messages and closure-free KPUI route payloads.

pub(crate) mod chrome_layout;
mod command;
pub(crate) mod explorer_click;
pub(crate) mod explorer_drag;
pub(crate) mod explorer_tabs_ops;
pub(crate) mod feedback;
mod g3;
pub(crate) mod git_log_lsp;
pub(crate) mod impact;
pub(crate) mod menu_bar;
pub(crate) mod palette_edit_ops;
pub(crate) mod preview_actions;
mod reduce;
pub(crate) mod reduce_editor_settings;
pub(crate) mod reduce_tools;
pub(crate) mod search_quick_open;
pub(crate) mod settings_draft_plugins;
pub(crate) mod settings_h3;
mod settings_h3_editor;
pub(crate) mod terminal_g1;

pub(crate) use self::g3::G3Command;

use std::cell::RefCell;
use std::rc::Rc;

use kode_core::services::ViewId;
use kpui::kernel::RegisterError;
use kpui::platform::PlatformCommand;
use kpui::prelude::{AppSetup, Route, ValueState, WindowId};

pub(crate) use self::command::Command;
pub(crate) use self::reduce::reduce_workbench;
use super::controller::KodeWorkbench;
use super::shell_state::{
    ConfirmCloseChoice, DockArea, PanelId, PathInterner, PopupKind, ShellState, StripeZone,
    TerminalShellChoice,
};
use super::theme::UiTheme;

/// Effect tag consumed by the safe host boundary after close negotiation succeeds.
pub(crate) const WINDOW_CLOSE_EFFECT: u32 = 0x4b44_4301; // TOKEN-ALLOW: host effect identifier, not a color
/// Effect tag retained for a native host that exposes minimize through its own safe adapter.
pub(crate) const WINDOW_MINIMIZE_EFFECT: u32 = 0x4b44_4302; // TOKEN-ALLOW: host effect identifier, not a color
/// Effect tag retained for a native host that exposes maximize through its own safe adapter.
pub(crate) const WINDOW_MAXIMIZE_EFFECT: u32 = 0x4b44_4303; // TOKEN-ALLOW: host effect identifier, not a color

/// Native title-bar action requested through a real icon button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowAction {
    Minimize,
    Maximize,
    Close,
}

impl WindowAction {
    /// Returns the stable route representation.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::Minimize => 0,
            Self::Maximize => 1,
            Self::Close => 2,
        }
    }

    /// Decodes a title-bar action without aliasing invalid input to Close.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Minimize),
            1 => Some(Self::Maximize),
            2 => Some(Self::Close),
            _ => None,
        }
    }

    /// Returns the effect tag associated with this native action.
    pub(crate) const fn effect_tag(self) -> u32 {
        match self {
            Self::Minimize => WINDOW_MINIMIZE_EFFECT,
            Self::Maximize => WINDOW_MAXIMIZE_EFFECT,
            Self::Close => WINDOW_CLOSE_EFFECT,
        }
    }
}

/// Every interactive action accepted by the workbench's synchronous reducer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WorkbenchMsg {
    ToggleLeftPanel(PanelId),
    ToggleRightPanel(PanelId),
    ToggleBottomPanel(PanelId),
    OpenFile(u64),
    OpenLocation(u64),
    #[cfg_attr(not(test), allow(dead_code, reason = "Message variant exercised by D6/Explorer tests; route removed in K3"))]
    ToggleDir(u64),
    ActivateTab(ViewId),
    CloseTab(ViewId),
    CollapseAllDirs,
    RefreshExplorer,
    LocateActiveFile,
    ToggleSettings,
    SetSettingsCategory(usize),
    SetTheme(UiTheme),
    ReturnToEditor,
    CloseVetoCancel,
    CloseVetoApprove,
    SaveAndApproveClose,
    WindowAction(WindowAction),
    HidePanel(PanelId),
    RestorePanel(PanelId),
    MovePanel(PanelId, DockArea),
    ToggleOverflow(StripeZone),
    NewTerminal,
    CloseTerminal,
    ToggleSearchCase,
    ToggleSearchWholeWord,
    ToggleSearchRegex,
    RunSearch,
    NewFile,
    NewFolder,
    NewTab,
    SplitEditor,
    SplitRight,
    SplitDown,
    CloseSplit,
    MoveTabToOtherPane,
    FocusNextPane,
    FocusPrevPane,
    TogglePreview,
    PreviewAction(u64),
    CommitStub,
    GroupByStatus,
    GroupByDir,
    GroupByFlat,
    GitLog,
    GitConsole,
    ProblemsCurrent,
    ProblemsProject,
    TogglePopup(PopupKind),
    TopMenuAction(u64),
    TabOverflowPrev,
    TabOverflowNext,
    TabRailAction(u64),
    EditorContextAction(u64),
    JumpToLine(u64),
    CloseOverlays,
    ToggleIgnoredFiles,
    SaveActive,
    ToggleLeftDock,
    ToggleBottomDock,
    OpenGitLog,
    OpenCommit,
    FocusEditor,
    FocusSearch,
    FocusCommit,
    FocusTerminal,
    FocusGitLogFilter,
    SwitchTerminalSession(u64),
    DismissNotice,
    DiscardAndApproveClose,
    ConfirmNewEntry,
    CancelNewEntry,
    ToggleStageFile(u64),
    ToggleStageFolder(u64),
    ToggleCommitFolder(u64),
    CheckoutBranch(u64),
    CommitSelected,
    CommitAndPush,
    RetryPendingPush,
    ToggleAmend,
    CommitExpandAll,
    CommitCollapseAll,
    CommitRefresh,
    PromptStageRemaining,
    PromptUnstageAll,
    PromptViewHunk,
    PromptSaveAndStage,
    PromptStageDiskOnly,
    DismissCommitPrompt,
    DismissPushBanner,
    DismissUpdatePrompt,
    UpdateProject,
    PushCurrentBranch,
    FocusBranchFilter,
    ToggleNewBranchInput,
    ConfirmNewBranch,
    CancelNewBranch,
    ToggleNewBranchCheckout,
    G3(G3Command),
    DiffToggleFold(u64),
    DiffJumpToHunk(u64),
    DiffRevertHunk(u64),
    DiffStageHunk(u64),
    GitLogSelectCommit(u64),
    GitLogSelectBranch(u64),
    GitLogSelectParent(u64),
    GitLogOpenCommitFile(u64),
    GitLogToggleDir(u64),
    SettingsToggleWordWrap,
    SettingsToggleLineNumbers,
    SettingsFontSizeDec,
    SettingsFontSizeInc,
    SettingsTabSize(u8),
    SettingsSetShell(TerminalShellChoice),
    SettingsSetConfirmClose(ConfirmCloseChoice),
    SettingsToggleIgnoreRules,
    SettingsToggleGitAutoRefresh,
    SettingsToggleLspEnabled,
    SettingsTogglePluginsAutoActivate,
    SettingsToggleAutoSave,
    SettingsClearSearch,
    SettingsFocusSearch,
    ClosePreview,
    TabHistoryBack,
    TabHistoryForward,
    PreviewModeSet(super::tabs_state::PreviewMode),
    ImageFitReset,
    OpenActiveAsHex,
    OpenCsvPreview,
    OpenHexPreview,
    OpenImagePreview,
    FileCopy,
    FileCut,
    FilePaste,
    FindToggleCase,
    FindToggleWholeWord,
    FindToggleRegex,
    FindToggleInSelection,
    FindFocusQuery,
    FindPrev,
    FindNext,
    FindReplaceOne,
    FindReplaceAll,
    FindClose,
    OpenFolderDialog,
    SelectRecentWorkspace(u64),
    OpenQuickOpen(u64),
    TabContextAction(u64),
    SearchToggleFilter,
    SearchToggleReplace,
    SearchToggleFileCollapse(u64),
    OpenExplorerMenu(u64),
    ExplorerDrag(u64),
    ExplorerMenuAction(u64),
    OpenTabMenu(ViewId),
    QuickOpenAcceptRow(usize),
    SearchFocusQuery,
    SearchFocusInclude,
    SearchFocusExclude,
    SearchFocusReplace,
    SearchReplaceAll,
    SearchOpenInEditorTab,
    SearchSetScope(u64),
    SearchTogglePreserveCase,
    SearchToggleIncludeIgnored,
    SearchConfirmReplaceAll,
    SearchCancelReplaceAll,
    SearchCollapseAll,
    SearchExpandAll,
    SearchToggleViewMode,
    SearchReplaceCurrent(u64),
    SearchReplaceFile(u64),
    SearchDismissHit(u64),
    SearchDismissFile(u64),
    FocusSplitGroup(u64),
    ExplorerTrashConfirm,
    ExplorerTrashCancel,
    W9(git_log_lsp::W9Msg),
    W10(chrome_layout::W10Msg),
    TerminalG1Action(u64),
    SettingsH3(u64),
    WelcomeAction(u64),
    Statusbar(super::emit::statusbar::actions::StatusbarMsg),
    CommitE2(super::emit::project::commit::actions::CommitE2Msg),
    ResolveMergeConflict(u64),
    Feedback(feedback::FeedbackMsg),
    Noop,
}
/// Application-owned state sharing the existing domain controller and additive path interner.
#[derive(Clone, Debug)]
pub(crate) struct WorkbenchState {
    pub(crate) controller: Rc<RefCell<KodeWorkbench>>,
    pub(crate) paths: Rc<RefCell<PathInterner>>,
    pub(crate) shell: ShellState,
    pub(crate) window_id: WindowId,
    pub(crate) pending_commands: Vec<PlatformCommand>,
    pub(crate) lsp_bridge: super::lsp_bridge::LspBridge,
    pub(crate) amend_draft: super::controller::git_commit::quick_ops::AmendDraftState,
    pub(crate) ime_composing: bool,
    pub(crate) ime_composition: Option<kpui::types::ImeComposition>,
    pub(crate) w10: chrome_layout::W10State,
}

impl WorkbenchState {
    /// Creates inert framework state around the already assembled product domains.
    pub(crate) fn new(controller: Rc<RefCell<KodeWorkbench>>, window_id: WindowId) -> Self {
        let mut shell = ShellState::default();
        super::services::ops_bridge::flush_ops_logs(&mut shell, feedback::current_epoch_ms());
        let w10 = chrome_layout::W10State::from_settings(&shell.settings);
        Self {
            controller,
            paths: Rc::new(RefCell::new(PathInterner::default())),
            shell,
            window_id,
            pending_commands: Vec::new(),
            lsp_bridge: super::lsp_bridge::LspBridge::new(),
            amend_draft: super::controller::git_commit::quick_ops::AmendDraftState::default(),
            ime_composing: false,
            ime_composition: None,
            w10,
        }
    }
}

/// Strongly typed routes retained by `AppRuntime` and bound during emission.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkbenchRoutes {
    pub(crate) toggle_left: Route<u64>,
    pub(crate) toggle_right: Route<u64>,
    pub(crate) toggle_bottom: Route<u64>,
    pub(crate) open_file: Route<u64>,
    pub(crate) open_location: Route<u64>,
    pub(crate) switch_terminal_session: Route<u64>,
    pub(crate) activate_tab: Route<u64>,
    pub(crate) close_tab: Route<u64>,
    pub(crate) tab_rail_action: Route<u64>,
    pub(crate) jump_to_line: Route<u64>,
    pub(crate) command: Route<u64>,
    pub(crate) top_menu: Route<u64>,
    pub(crate) hide_panel: Route<u64>,
    pub(crate) restore_panel: Route<u64>,
    pub(crate) move_panel: Route<u64>,
    pub(crate) toggle_overflow: Route<u64>,
    pub(crate) set_theme: Route<u64>,
    pub(crate) window_action: Route<u64>,
    pub(crate) toggle_stage_file: Route<u64>,
    pub(crate) toggle_stage_folder: Route<u64>,
    pub(crate) toggle_commit_folder: Route<u64>,
    pub(crate) checkout_branch: Route<u64>,
    pub(crate) diff_toggle_fold: Route<u64>,
    pub(crate) diff_jump_to_hunk: Route<u64>,
    pub(crate) diff_revert_hunk: Route<u64>,
    pub(crate) diff_stage_hunk: Route<u64>,
    pub(crate) git_log_select_commit: Route<u64>,
    pub(crate) git_log_select_branch: Route<u64>,
    pub(crate) git_log_select_parent: Route<u64>,
    pub(crate) git_log_open_file: Route<u64>,
    pub(crate) git_log_toggle_dir: Route<u64>,
    pub(crate) open_recent_project: Route<u64>,
    pub(crate) tab_context_action: Route<u64>,
    pub(crate) search_toggle_file: Route<u64>,
    pub(crate) search_replace_current: Route<u64>,
    pub(crate) search_replace_file: Route<u64>,
    pub(crate) search_dismiss_hit: Route<u64>,
    pub(crate) search_dismiss_file: Route<u64>,
    pub(crate) explorer_context_menu: Route<u64>,
    pub(crate) explorer_menu_action: Route<u64>,
    pub(crate) editor_context_action: Route<u64>,
    pub(crate) explorer_drag: Route<u64>,
    pub(crate) open_tab_menu: Route<u64>,
    pub(crate) quick_open_accept: Route<u64>,
    pub(crate) focus_split_group: Route<u64>,
    pub(crate) git_log_w9: crate::workbench_app::emit::bottom::git_log::GitLogW9Routes,
    pub(crate) lsp_w9: git_log_lsp::LspW9Routes,
    pub(crate) extra_w9: git_log_lsp::ExtraW9Routes,
    pub(crate) w10: chrome_layout::W10Routes,
    pub(crate) terminal_g1: Route<u64>,
    pub(crate) settings_h3: Route<u64>,
    pub(crate) welcome_action: Route<u64>,
    pub(crate) statusbar: Route<u64>,
    pub(crate) preview_action: Route<u64>,
    pub(crate) commit_e2: Route<u64>,
    pub(crate) resolve_merge_conflict: Route<u64>,
    pub(crate) feedback: Route<u64>,
}

impl WorkbenchRoutes {
    /// Registers each decoder independently so view and path payloads remain full 64-bit values.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    ) -> Result<Self, RegisterError> {
        Ok(Self {
            toggle_left: setup.route(decode_toggle_left)?,
            toggle_right: setup.route(decode_toggle_right)?,
            toggle_bottom: setup.route(decode_toggle_bottom)?,
            open_file: setup.route(WorkbenchMsg::OpenFile)?,
            open_location: setup.route(WorkbenchMsg::OpenLocation)?,
            switch_terminal_session: setup.route(WorkbenchMsg::SwitchTerminalSession)?,
            activate_tab: setup.route(|raw| WorkbenchMsg::ActivateTab(ViewId::new(raw)))?,
            close_tab: setup.route(|raw| WorkbenchMsg::CloseTab(ViewId::new(raw)))?,
            tab_rail_action: setup.route(WorkbenchMsg::TabRailAction)?,
            jump_to_line: setup.route(WorkbenchMsg::JumpToLine)?,
            command: setup.route(Command::decode)?,
            top_menu: setup.route(WorkbenchMsg::TopMenuAction)?,
            hide_panel: setup.route(decode_hide_panel)?,
            restore_panel: setup.route(decode_restore_panel)?,
            move_panel: setup.route(decode_move_panel)?,
            toggle_overflow: setup.route(decode_toggle_overflow)?,
            set_theme: setup.route(|raw| WorkbenchMsg::SetTheme(UiTheme::from_raw(raw)))?,
            window_action: setup.route(decode_window_action)?,
            toggle_stage_file: setup.route(WorkbenchMsg::ToggleStageFile)?,
            toggle_stage_folder: setup.route(WorkbenchMsg::ToggleStageFolder)?,
            toggle_commit_folder: setup.route(WorkbenchMsg::ToggleCommitFolder)?,
            checkout_branch: setup.route(WorkbenchMsg::CheckoutBranch)?,
            diff_toggle_fold: setup.route(WorkbenchMsg::DiffToggleFold)?,
            diff_jump_to_hunk: setup.route(WorkbenchMsg::DiffJumpToHunk)?,
            diff_revert_hunk: setup.route(WorkbenchMsg::DiffRevertHunk)?,
            diff_stage_hunk: setup.route(WorkbenchMsg::DiffStageHunk)?,
            git_log_select_commit: setup.route(WorkbenchMsg::GitLogSelectCommit)?,
            git_log_select_branch: setup.route(WorkbenchMsg::GitLogSelectBranch)?,
            git_log_select_parent: setup.route(WorkbenchMsg::GitLogSelectParent)?,
            git_log_open_file: setup.route(WorkbenchMsg::GitLogOpenCommitFile)?,
            git_log_toggle_dir: setup.route(WorkbenchMsg::GitLogToggleDir)?,
            open_recent_project: setup.route(WorkbenchMsg::SelectRecentWorkspace)?,
            tab_context_action: setup.route(WorkbenchMsg::TabContextAction)?,
            search_toggle_file: setup.route(WorkbenchMsg::SearchToggleFileCollapse)?,
            search_replace_current: setup.route(WorkbenchMsg::SearchReplaceCurrent)?,
            search_replace_file: setup.route(WorkbenchMsg::SearchReplaceFile)?,
            search_dismiss_hit: setup.route(WorkbenchMsg::SearchDismissHit)?,
            search_dismiss_file: setup.route(WorkbenchMsg::SearchDismissFile)?,
            explorer_context_menu: setup.route(WorkbenchMsg::OpenExplorerMenu)?,
            explorer_menu_action: setup.route(WorkbenchMsg::ExplorerMenuAction)?,
            editor_context_action: setup.route(WorkbenchMsg::EditorContextAction)?,
            explorer_drag: setup.route(WorkbenchMsg::ExplorerDrag)?,
            open_tab_menu: setup.route(|raw| WorkbenchMsg::OpenTabMenu(ViewId::new(raw)))?,
            quick_open_accept: setup.route(|raw| WorkbenchMsg::QuickOpenAcceptRow(raw as usize))?,
            focus_split_group: setup.route(WorkbenchMsg::FocusSplitGroup)?,
            git_log_w9: git_log_lsp::register_git_log_w9_routes(setup)?,
            lsp_w9: git_log_lsp::register_lsp_w9_routes(setup)?,
            extra_w9: git_log_lsp::register_extra_w9_routes(setup)?,
            w10: chrome_layout::register_w10_routes(setup)?,
            terminal_g1: terminal_g1::register_terminal_g1_route(setup)?,
            settings_h3: settings_h3::register_settings_h3_route(setup)?,
            welcome_action: setup.route(WorkbenchMsg::WelcomeAction)?,
            statusbar: super::emit::statusbar::actions::register_statusbar_route(setup)?,
            preview_action: setup.route(WorkbenchMsg::PreviewAction)?,
            commit_e2: super::emit::project::commit::actions::register_commit_e2_route(setup)?,
            resolve_merge_conflict: setup.route(WorkbenchMsg::ResolveMergeConflict)?,
            feedback: feedback::register_feedback_route(setup)?,
        })
    }
}

/// Packs two small stable enums without narrowing either public identity.
pub(crate) const fn pack_panel_area(panel: PanelId, area: DockArea) -> u64 {
    panel.raw() | (area.raw() << 8)
}

fn decode_toggle_left(raw: u64) -> WorkbenchMsg { panel_message(raw, DockArea::Left) }
fn decode_toggle_right(raw: u64) -> WorkbenchMsg { panel_message(raw, DockArea::Right) }
fn decode_toggle_bottom(raw: u64) -> WorkbenchMsg { panel_message(raw, DockArea::Bottom) }

fn panel_message(raw: u64, area: DockArea) -> WorkbenchMsg {
    PanelId::from_raw(raw).map_or(WorkbenchMsg::Noop, |panel| match area {
        DockArea::Left => WorkbenchMsg::ToggleLeftPanel(panel),
        DockArea::Right => WorkbenchMsg::ToggleRightPanel(panel),
        DockArea::Bottom => WorkbenchMsg::ToggleBottomPanel(panel),
    })
}

fn decode_hide_panel(raw: u64) -> WorkbenchMsg {
    PanelId::from_raw(raw).map_or(WorkbenchMsg::Noop, WorkbenchMsg::HidePanel)
}

fn decode_restore_panel(raw: u64) -> WorkbenchMsg {
    PanelId::from_raw(raw).map_or(WorkbenchMsg::Noop, WorkbenchMsg::RestorePanel)
}

fn decode_move_panel(raw: u64) -> WorkbenchMsg {
    let panel = PanelId::from_raw(raw & 0xff);
    let area = DockArea::from_raw((raw >> 8) & 0xff);
    match (panel, area) {
        (Some(panel), Some(area)) => WorkbenchMsg::MovePanel(panel, area),
        _ => WorkbenchMsg::Noop,
    }
}

fn decode_toggle_overflow(raw: u64) -> WorkbenchMsg {
    let zone = match raw {
        0 => StripeZone::LeftTop,
        1 => StripeZone::LeftBottom,
        2 => StripeZone::RightTop,
        3 => StripeZone::RightBottom,
        _ => return WorkbenchMsg::Noop,
    };
    WorkbenchMsg::ToggleOverflow(zone)
}

fn decode_window_action(raw: u64) -> WorkbenchMsg {
    WindowAction::from_raw(raw).map_or(WorkbenchMsg::Noop, WorkbenchMsg::WindowAction)
}
