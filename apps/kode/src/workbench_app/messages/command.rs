// @author kongweiguang
#![deny(unsafe_code)]

//! Compact integer-encoded command payloads (`WP-G2`: `100..=139`, `WP-G3`: `140..=179`, `WP-P1`: `180..=219`).

use super::WorkbenchMsg;
use crate::workbench_app::shell_state::{ConfirmCloseChoice, PopupKind, TerminalShellChoice};

/// Unit-like commands share one route while retaining a typed public message enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    CollapseAllDirs,
    RefreshExplorer,
    LocateActiveFile,
    ToggleSettings,
    CloseVetoCancel,
    NewTerminal,
    CloseTerminal,
    ToggleSearchCase,
    ToggleSearchWholeWord,
    ToggleSearchRegex,
    NewFile,
    NewFolder,
    NewTab,
    SplitEditor,
    TogglePreview,
    GroupByStatus,
    GroupByDir,
    GroupByFlat,
    GitLog,
    GitConsole,
    ProblemsCurrent,
    ProblemsProject,
    SaveAndApproveClose,
    ToggleMenuPopup,
    ToggleProjectPopup,
    ToggleBranchPopup,
    ToggleExplorerMenu,
    ToggleTabOverflow,
    TabOverflowPrev,
    TabOverflowNext,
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
    DismissNotice,
    DiscardAndApproveClose,
    ConfirmNewEntry,
    CancelNewEntry,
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
    SettingsCategory(usize),
    SettingsToggleWordWrap,
    SettingsToggleLineNumbers,
    SettingsFontSizeDec,
    SettingsFontSizeInc,
    SettingsTabSize2,
    SettingsTabSize4,
    SettingsTabSize8,
    SettingsShellPwsh,
    SettingsShellCmd,
    SettingsShellSh,
    SettingsConfirmRunning,
    SettingsConfirmAlways,
    SettingsConfirmNever,
    SettingsToggleIgnoreRules,
    SettingsToggleGitAutoRefresh,
    SettingsToggleLspEnabled,
    SettingsToggleAutoSave,
    SettingsClearSearch,
    SettingsFocusSearch,
    ClosePreview,
    TabHistoryBack,
    TabHistoryForward,
    PreviewModeSource,
    PreviewModeSplit,
    PreviewModePreview,
    ImageFitReset,
    OpenActiveAsHex,
    FindToggleCase,
    FindToggleWholeWord,
    FindToggleRegex,
    FindToggleInSelection, FindFocusQuery, FindTogglePreserveCase, FindFocusReplace,
    FindPrev, FindNext, FindReplaceOne, FindReplaceAll, FindClose,
    OpenFolderDialog,
    OpenQuickOpenFiles,
    OpenQuickOpenGoToLine,
    OpenQuickOpenCommands,
    OpenQuickOpenSymbols,
    SearchToggleFilter,
    SearchToggleReplace,
    SearchFocusQuery,
    SearchFocusInclude,
    SearchFocusExclude,
    SearchFocusReplace,
    SearchReplaceAll,
    SearchOpenInEditorTab,
    SearchSetScope(u8),
    SearchTogglePreserveCase,
    SearchToggleIncludeIgnored,
    SearchConfirmReplaceAll,
    SearchCancelReplaceAll,
    SearchCollapseAll,
    SearchExpandAll,
    SearchToggleViewMode,
    ExplorerTrashConfirm,
    ExplorerTrashCancel,
    MoveTabToOtherPane, FocusNextPane,
    Noop,
}

impl Command {
    /// Encodes a command into its lossless integer route payload.
    pub(crate) const fn raw(self) -> u64 {
        if let Some(id) = self.raw_g2() {
            return id;
        }
        if let Some(id) = self.raw_p1() {
            return id;
        }
        if let Some(id) = self.raw_find() {
            return id;
        }
        if let Some(id) = self.raw_w8() {
            return id;
        }
        self.raw_base()
    }

    /// Encodes baseline Wave 3/4 command payloads.
    const fn raw_base(self) -> u64 {
        match self {
            Self::CollapseAllDirs => 1,
            Self::RefreshExplorer => 2,
            Self::LocateActiveFile => 3,
            Self::ToggleSettings => 4,
            Self::CloseVetoCancel => 6,
            Self::NewTerminal => 8,
            Self::CloseTerminal => 9,
            Self::ToggleSearchCase => 10,
            Self::ToggleSearchWholeWord => 11,
            Self::ToggleSearchRegex => 12,
            Self::NewFile => 14,
            Self::NewFolder => 15,
            Self::NewTab => 16,
            Self::SplitEditor => 17,
            Self::TogglePreview => 18,
            Self::GroupByStatus => 22,
            Self::GroupByDir => 23,
            Self::GroupByFlat => 24,
            Self::GitLog => 25,
            Self::GitConsole => 26,
            Self::ProblemsCurrent => 27,
            Self::ProblemsProject => 28,
            Self::SaveAndApproveClose => 29,
            Self::ToggleMenuPopup => 30,
            Self::ToggleProjectPopup => 31,
            Self::ToggleBranchPopup => 32,
            Self::ToggleExplorerMenu => 33,
            Self::CloseOverlays => 34,
            Self::ToggleIgnoredFiles => 35,
            Self::SaveActive => 36,
            Self::ToggleLeftDock => 37,
            Self::ToggleBottomDock => 38,
            Self::OpenGitLog => 39,
            Self::OpenCommit => 40,
            Self::FocusEditor => 41,
            Self::FocusSearch => 42,
            Self::FocusCommit => 43,
            Self::DismissNotice => 44,
            Self::DiscardAndApproveClose => 45,
            Self::ConfirmNewEntry => 46,
            Self::CancelNewEntry => 47,
            Self::ToggleTabOverflow => 48,
            Self::TabOverflowPrev => 49,
            Self::TabOverflowNext => 50,
            Self::FocusTerminal => 51,
            Self::FocusGitLogFilter => 52,
            Self::SettingsCategory(index) => 1_000 + index as u64,
            _ => 0,
        }
    }

    /// Encodes WP-G2 command payloads strictly reserved in `100..=139`.
    const fn raw_g2(self) -> Option<u64> {
        let id = match self {
            Self::CommitSelected => 100,
            Self::CommitAndPush => 101,
            Self::RetryPendingPush => 102,
            Self::ToggleAmend => 103,
            Self::CommitExpandAll => 104,
            Self::CommitCollapseAll => 105,
            Self::CommitRefresh => 106,
            Self::PromptStageRemaining => 107,
            Self::PromptUnstageAll => 108,
            Self::PromptViewHunk => 109,
            Self::PromptSaveAndStage => 110,
            Self::PromptStageDiskOnly => 111,
            Self::DismissCommitPrompt => 112,
            Self::DismissPushBanner => 113,
            Self::DismissUpdatePrompt => 114,
            Self::UpdateProject => 115,
            Self::PushCurrentBranch => 116,
            Self::FocusBranchFilter => 117,
            Self::ToggleNewBranchInput => 118,
            Self::ConfirmNewBranch => 119,
            Self::CancelNewBranch => 120,
            Self::ToggleNewBranchCheckout => 121,
            _ => return None,
        };
        Some(id)
    }

    /// Encodes WP-P1 command payloads strictly reserved in `180..=219`.
    const fn raw_p1(self) -> Option<u64> {
        Some(match self {
            Self::SettingsToggleWordWrap => 180, Self::SettingsToggleLineNumbers => 181,
            Self::SettingsFontSizeDec => 182, Self::SettingsFontSizeInc => 183,
            Self::SettingsTabSize2 => 184, Self::SettingsTabSize4 => 185,
            Self::SettingsTabSize8 => 186, Self::SettingsShellPwsh => 187,
            Self::SettingsShellCmd => 188, Self::SettingsShellSh => 189,
            Self::SettingsConfirmRunning => 190, Self::SettingsConfirmAlways => 191,
            Self::SettingsConfirmNever => 192, Self::SettingsToggleIgnoreRules => 193,
            Self::SettingsToggleGitAutoRefresh => 194, Self::SettingsToggleLspEnabled => 195,
            Self::SettingsToggleAutoSave => 199,
            Self::SettingsClearSearch => 200, Self::SettingsFocusSearch => 201,
            Self::ClosePreview => 203, Self::TabHistoryBack => 210,
            Self::TabHistoryForward => 211, Self::PreviewModeSource => 212,
            Self::PreviewModeSplit => 213, Self::PreviewModePreview => 214,
            Self::ImageFitReset => 215, Self::OpenActiveAsHex => 216,
            _ => return None,
        })
    }

    /// Encodes inline Find & Replace bar commands strictly reserved in `220..=229`.
    const fn raw_find(self) -> Option<u64> {
        Some(match self {
            Self::FindToggleCase => 220, Self::FindToggleWholeWord => 221,
            Self::FindToggleRegex => 222, Self::FindPrev => 223,
            Self::FindNext => 224, Self::FindReplaceOne => 225,
            Self::FindReplaceAll => 226, Self::FindClose => 227,
            Self::FindToggleInSelection => 228, Self::FindFocusQuery => 229,
            Self::FindTogglePreserveCase => 258, Self::FindFocusReplace => 259,
            _ => return None,
        })
    }

    /// Decodes inline Find & Replace bar commands strictly reserved in `220..=229`.
    const fn decode_find(raw: u64) -> WorkbenchMsg {
        match raw {
            220 => WorkbenchMsg::FindToggleCase, 221 => WorkbenchMsg::FindToggleWholeWord,
            222 => WorkbenchMsg::FindToggleRegex, 223 => WorkbenchMsg::FindPrev,
            224 => WorkbenchMsg::FindNext, 225 => WorkbenchMsg::FindReplaceOne,
            226 => WorkbenchMsg::FindReplaceAll, 227 => WorkbenchMsg::FindClose,
            228 => WorkbenchMsg::FindToggleInSelection, 229 => WorkbenchMsg::FindFocusQuery,
            _ => WorkbenchMsg::Noop,
        }
    }

    /// Encodes Wave 8 command payloads strictly reserved in `230..=259`.
    const fn raw_w8(self) -> Option<u64> {
        let id = match self {
            Self::OpenFolderDialog => 230,
            Self::OpenQuickOpenFiles => 231,
            Self::OpenQuickOpenGoToLine => 232,
            Self::OpenQuickOpenCommands => 233,
            Self::OpenQuickOpenSymbols => 234,
            Self::SearchToggleFilter => 235,
            Self::SearchToggleReplace => 236,
            Self::SearchFocusQuery => 255,
            Self::SearchFocusInclude => 237,
            Self::SearchFocusExclude => 238,
            Self::SearchFocusReplace => 239,
            Self::SearchReplaceAll => 240,
            Self::SearchConfirmReplaceAll => 241,
            Self::SearchCancelReplaceAll => 242,
            Self::SearchCollapseAll => 243,
            Self::SearchExpandAll => 244,
            Self::ExplorerTrashConfirm => 247,
            Self::ExplorerTrashCancel => 248,
            Self::SearchToggleViewMode => 249,
            Self::SearchOpenInEditorTab => 250,
            Self::SearchSetScope(idx) => 251 + (if idx > 3 { 3 } else { idx }) as u64,
            Self::SearchTogglePreserveCase => 256, Self::SearchToggleIncludeIgnored => 257,
            Self::MoveTabToOtherPane => 265, Self::FocusNextPane => 266,
            _ => return None,
        };
        Some(id)
    }

    /// Decodes Wave 8 command payloads strictly reserved in `230..=259`.
    const fn decode_w8(raw: u64) -> WorkbenchMsg {
        match raw {
            230 => WorkbenchMsg::OpenFolderDialog,
            231 => WorkbenchMsg::OpenQuickOpen(0),
            232 => WorkbenchMsg::OpenQuickOpen(1),
            233 => WorkbenchMsg::OpenQuickOpen(2),
            234 => WorkbenchMsg::OpenQuickOpen(3),
            235 => WorkbenchMsg::SearchToggleFilter,
            236 => WorkbenchMsg::SearchToggleReplace,
            255 => WorkbenchMsg::SearchFocusQuery,
            237 => WorkbenchMsg::SearchFocusInclude,
            238 => WorkbenchMsg::SearchFocusExclude,
            239 => WorkbenchMsg::SearchFocusReplace,
            240 => WorkbenchMsg::SearchReplaceAll,
            241 => WorkbenchMsg::SearchConfirmReplaceAll,
            242 => WorkbenchMsg::SearchCancelReplaceAll,
            243 => WorkbenchMsg::SearchCollapseAll,
            244 => WorkbenchMsg::SearchExpandAll,
            247 => WorkbenchMsg::ExplorerTrashConfirm,
            248 => WorkbenchMsg::ExplorerTrashCancel,
            249 => WorkbenchMsg::SearchToggleViewMode,
            250 => WorkbenchMsg::SearchOpenInEditorTab,
            251 => WorkbenchMsg::SearchSetScope(0),
            252 => WorkbenchMsg::SearchSetScope(1),
            253 => WorkbenchMsg::SearchSetScope(2),
            254 => WorkbenchMsg::SearchSetScope(3),
            256 => WorkbenchMsg::SearchTogglePreserveCase, 257 => WorkbenchMsg::SearchToggleIncludeIgnored,
            258 => WorkbenchMsg::SearchSetScope(100), 259 => WorkbenchMsg::SearchSetScope(101),
            _ => WorkbenchMsg::Noop,
        }
    }

    /// Decodes a shared command payload and maps it to the public message.
    pub(crate) const fn decode(raw: u64) -> WorkbenchMsg {
        match raw {
            100..=139 => Self::decode_g2(raw),
            140..=179 | 260..=264 => match super::G3Command::decode(raw) {
                Some(message) => message,
                None => WorkbenchMsg::Noop,
            },
            180..=219 => Self::decode_p1(raw),
            220..=229 => Self::decode_find(raw),
            230..=259 => Self::decode_w8(raw),
            265 => WorkbenchMsg::MoveTabToOtherPane, 266 => WorkbenchMsg::FocusNextPane, 267 => WorkbenchMsg::FocusPrevPane,
            value if value >= 1_000 => WorkbenchMsg::SetSettingsCategory((value - 1_000) as usize),
            other => Self::decode_base(other),
        }
    }

    /// Decodes baseline Wave 3/4 command payloads.
    const fn decode_base(raw: u64) -> WorkbenchMsg {
        match raw {
            1 => WorkbenchMsg::CollapseAllDirs,
            2 => WorkbenchMsg::RefreshExplorer,
            3 => WorkbenchMsg::LocateActiveFile,
            4 => WorkbenchMsg::ToggleSettings,
            5 => WorkbenchMsg::ReturnToEditor,
            6 => WorkbenchMsg::CloseVetoCancel,
            7 => WorkbenchMsg::CloseVetoApprove,
            8 => WorkbenchMsg::NewTerminal,
            9 => WorkbenchMsg::CloseTerminal,
            10 => WorkbenchMsg::ToggleSearchCase,
            11 => WorkbenchMsg::ToggleSearchWholeWord,
            12 => WorkbenchMsg::ToggleSearchRegex,
            13 => WorkbenchMsg::RunSearch,
            14 => WorkbenchMsg::NewFile,
            15 => WorkbenchMsg::NewFolder,
            16 => WorkbenchMsg::NewTab,
            17 => WorkbenchMsg::SplitEditor,
            18 => WorkbenchMsg::TogglePreview,
            19 => WorkbenchMsg::CommitStub,
            22 => WorkbenchMsg::GroupByStatus,
            23 => WorkbenchMsg::GroupByDir,
            24 => WorkbenchMsg::GroupByFlat,
            25 => WorkbenchMsg::GitLog,
            26 => WorkbenchMsg::GitConsole,
            27 => WorkbenchMsg::ProblemsCurrent,
            28 => WorkbenchMsg::ProblemsProject,
            29 => WorkbenchMsg::SaveAndApproveClose,
            30 => WorkbenchMsg::TogglePopup(PopupKind::Menu),
            31 => WorkbenchMsg::TogglePopup(PopupKind::Project),
            32 => WorkbenchMsg::TogglePopup(PopupKind::Branch),
            33 => WorkbenchMsg::TogglePopup(PopupKind::ExplorerMore),
            34 => WorkbenchMsg::CloseOverlays,
            35 => WorkbenchMsg::ToggleIgnoredFiles,
            36 => WorkbenchMsg::SaveActive,
            37 => WorkbenchMsg::ToggleLeftDock,
            38 => WorkbenchMsg::ToggleBottomDock,
            39 => WorkbenchMsg::OpenGitLog,
            40 => WorkbenchMsg::OpenCommit,
            41 => WorkbenchMsg::FocusEditor,
            42 => WorkbenchMsg::FocusSearch,
            43 => WorkbenchMsg::FocusCommit,
            44 => WorkbenchMsg::DismissNotice,
            45 => WorkbenchMsg::DiscardAndApproveClose,
            46 => WorkbenchMsg::ConfirmNewEntry,
            47 => WorkbenchMsg::CancelNewEntry,
            48 => WorkbenchMsg::TogglePopup(PopupKind::TabOverflow),
            49 => WorkbenchMsg::TabOverflowPrev,
            50 => WorkbenchMsg::TabOverflowNext,
            51 => WorkbenchMsg::FocusTerminal,
            52 => WorkbenchMsg::FocusGitLogFilter,
            _ => WorkbenchMsg::Noop,
        }
    }

    /// Decodes WP-G2 command payloads strictly reserved in `100..=139`.
    const fn decode_g2(raw: u64) -> WorkbenchMsg {
        match raw {
            100 => WorkbenchMsg::CommitSelected,
            101 => WorkbenchMsg::CommitAndPush,
            102 => WorkbenchMsg::RetryPendingPush,
            103 => WorkbenchMsg::ToggleAmend,
            104 => WorkbenchMsg::CommitExpandAll,
            105 => WorkbenchMsg::CommitCollapseAll,
            106 => WorkbenchMsg::CommitRefresh,
            107 => WorkbenchMsg::PromptStageRemaining,
            108 => WorkbenchMsg::PromptUnstageAll,
            109 => WorkbenchMsg::PromptViewHunk,
            110 => WorkbenchMsg::PromptSaveAndStage,
            111 => WorkbenchMsg::PromptStageDiskOnly,
            112 => WorkbenchMsg::DismissCommitPrompt,
            113 => WorkbenchMsg::DismissPushBanner,
            114 => WorkbenchMsg::DismissUpdatePrompt,
            115 => WorkbenchMsg::UpdateProject,
            116 => WorkbenchMsg::PushCurrentBranch,
            117 => WorkbenchMsg::FocusBranchFilter,
            118 => WorkbenchMsg::ToggleNewBranchInput,
            119 => WorkbenchMsg::ConfirmNewBranch,
            120 => WorkbenchMsg::CancelNewBranch,
            121 => WorkbenchMsg::ToggleNewBranchCheckout,
            _ => WorkbenchMsg::Noop,
        }
    }

    /// Decodes WP-P1 command payloads strictly reserved in `180..=219`.
    const fn decode_p1(raw: u64) -> WorkbenchMsg {
        match raw {
            180 => WorkbenchMsg::SettingsToggleWordWrap,
            181 => WorkbenchMsg::SettingsToggleLineNumbers,
            182 => WorkbenchMsg::SettingsFontSizeDec,
            183 => WorkbenchMsg::SettingsFontSizeInc,
            184 => WorkbenchMsg::SettingsTabSize(2),
            185 => WorkbenchMsg::SettingsTabSize(4),
            186 => WorkbenchMsg::SettingsTabSize(8),
            187 => WorkbenchMsg::SettingsSetShell(TerminalShellChoice::Pwsh),
            188 => WorkbenchMsg::SettingsSetShell(TerminalShellChoice::Cmd),
            189 => WorkbenchMsg::SettingsSetShell(TerminalShellChoice::Sh),
            190 => WorkbenchMsg::SettingsSetConfirmClose(ConfirmCloseChoice::Running),
            191 => WorkbenchMsg::SettingsSetConfirmClose(ConfirmCloseChoice::Always),
            192 => WorkbenchMsg::SettingsSetConfirmClose(ConfirmCloseChoice::Never),
            193 => WorkbenchMsg::SettingsToggleIgnoreRules,
            194 => WorkbenchMsg::SettingsToggleGitAutoRefresh,
            195 => WorkbenchMsg::SettingsToggleLspEnabled,
            197 => WorkbenchMsg::SettingsTogglePluginsAutoActivate,
            199 => WorkbenchMsg::SettingsToggleAutoSave,
            200 => WorkbenchMsg::SettingsClearSearch,
            201 => WorkbenchMsg::SettingsFocusSearch,
            203 => WorkbenchMsg::ClosePreview,
            204 => WorkbenchMsg::OpenCsvPreview,
            205 => WorkbenchMsg::OpenHexPreview,
            206 => WorkbenchMsg::OpenImagePreview,
            207 => WorkbenchMsg::FileCopy,
            208 => WorkbenchMsg::FileCut,
            209 => WorkbenchMsg::FilePaste,
            210 => WorkbenchMsg::TabHistoryBack,
            211 => WorkbenchMsg::TabHistoryForward,
            212 => WorkbenchMsg::PreviewModeSet(crate::workbench_app::tabs_state::PreviewMode::Source),
            213 => WorkbenchMsg::PreviewModeSet(crate::workbench_app::tabs_state::PreviewMode::Split),
            214 => WorkbenchMsg::PreviewModeSet(crate::workbench_app::tabs_state::PreviewMode::Preview),
            215 => WorkbenchMsg::ImageFitReset,
            216 => WorkbenchMsg::OpenActiveAsHex,
            217 => WorkbenchMsg::SplitRight, 218 => WorkbenchMsg::SplitDown, 219 => WorkbenchMsg::CloseSplit,
            _ => WorkbenchMsg::Noop,
        }
    }
}
