// @author kongweiguang

//! Typed workbench messages and closure-free KPUI route payloads.

mod reduce;

use std::cell::RefCell;
use std::rc::Rc;

use kode_core::services::ViewId;
use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Route, ValueState, WindowId};

pub(crate) use self::reduce::reduce_workbench;
use super::controller::KodeWorkbench;
use super::shell_state::{DockArea, PanelId, PathInterner, ShellState, StripeZone};
use super::theme::UiTheme;

/// Effect tag consumed by the safe host boundary after close negotiation succeeds.
pub(crate) const WINDOW_CLOSE_EFFECT: u32 = 0x4b44_4301;
/// Effect tag retained for a native host that exposes minimize through its own safe adapter.
pub(crate) const WINDOW_MINIMIZE_EFFECT: u32 = 0x4b44_4302;
/// Effect tag retained for a native host that exposes maximize through its own safe adapter.
pub(crate) const WINDOW_MAXIMIZE_EFFECT: u32 = 0x4b44_4303;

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
    SetSearchQuery(u64),
    ToggleSearchCase,
    ToggleSearchWholeWord,
    ToggleSearchRegex,
    RunSearch,
    SetCommitMessage(u64),
    NewFile,
    NewFolder,
    NewTab,
    SplitEditor,
    TogglePreview,
    CommitStub,
    GroupByStatus,
    GroupByDir,
    GroupByFlat,
    GitLog,
    GitConsole,
    ProblemsCurrent,
    ProblemsProject,
    Noop,
}

/// Unit-like commands share one route while retaining a typed public message enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    CollapseAllDirs,
    RefreshExplorer,
    LocateActiveFile,
    ToggleSettings,
    ReturnToEditor,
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
    CommitStub,
    GroupByStatus,
    GroupByDir,
    GroupByFlat,
    GitLog,
    GitConsole,
    ProblemsCurrent,
    ProblemsProject,
    SaveAndApproveClose,
    SettingsCategory(usize),
    Noop,
}

impl Command {
    /// Encodes a command into its lossless integer route payload.
    pub(crate) const fn raw(self) -> u64 {
        match self {
            Self::CollapseAllDirs => 1,
            Self::RefreshExplorer => 2,
            Self::LocateActiveFile => 3,
            Self::ToggleSettings => 4,
            Self::ReturnToEditor => 5,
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
            Self::CommitStub => 19,
            Self::GroupByStatus => 22,
            Self::GroupByDir => 23,
            Self::GroupByFlat => 24,
            Self::GitLog => 25,
            Self::GitConsole => 26,
            Self::ProblemsCurrent => 27,
            Self::ProblemsProject => 28,
            Self::SaveAndApproveClose => 29,
            Self::SettingsCategory(index) => 1_000 + index as u64,
            Self::Noop => 0,
        }
    }

    /// Decodes a shared command payload and maps it to the public message.
    pub(crate) const fn decode(raw: u64) -> WorkbenchMsg {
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
            0 => WorkbenchMsg::Noop,
            value if value >= 1_000 => WorkbenchMsg::SetSettingsCategory((value - 1_000) as usize),
            _ => WorkbenchMsg::Noop,
        }
    }
}

/// Application-owned state sharing the existing domain controller and additive path interner.
#[derive(Clone, Debug)]
pub(crate) struct WorkbenchState {
    pub(crate) controller: Rc<RefCell<KodeWorkbench>>,
    pub(crate) paths: Rc<RefCell<PathInterner>>,
    pub(crate) shell: ShellState,
    pub(crate) window_id: WindowId,
}

impl WorkbenchState {
    /// Creates inert framework state around the already assembled product domains.
    pub(crate) fn new(controller: Rc<RefCell<KodeWorkbench>>, window_id: WindowId) -> Self {
        Self {
            controller,
            paths: Rc::new(RefCell::new(PathInterner::default())),
            shell: ShellState::default(),
            window_id,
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
    pub(crate) toggle_dir: Route<u64>,
    pub(crate) activate_tab: Route<u64>,
    pub(crate) close_tab: Route<u64>,
    pub(crate) command: Route<u64>,
    pub(crate) hide_panel: Route<u64>,
    pub(crate) restore_panel: Route<u64>,
    pub(crate) move_panel: Route<u64>,
    pub(crate) toggle_overflow: Route<u64>,
    pub(crate) set_theme: Route<u64>,
    pub(crate) window_action: Route<u64>,
    pub(crate) search_query: Route<u64>,
    pub(crate) commit_message: Route<u64>,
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
            toggle_dir: setup.route(WorkbenchMsg::ToggleDir)?,
            activate_tab: setup.route(|raw| WorkbenchMsg::ActivateTab(ViewId::new(raw)))?,
            close_tab: setup.route(|raw| WorkbenchMsg::CloseTab(ViewId::new(raw)))?,
            command: setup.route(Command::decode)?,
            hide_panel: setup.route(decode_hide_panel)?,
            restore_panel: setup.route(decode_restore_panel)?,
            move_panel: setup.route(decode_move_panel)?,
            toggle_overflow: setup.route(decode_toggle_overflow)?,
            set_theme: setup.route(|raw| WorkbenchMsg::SetTheme(UiTheme::from_raw(raw)))?,
            window_action: setup.route(decode_window_action)?,
            search_query: setup.route(WorkbenchMsg::SetSearchQuery)?,
            commit_message: setup.route(WorkbenchMsg::SetCommitMessage)?,
        })
    }
}

/// Packs two small stable enums without narrowing either public identity.
pub(crate) const fn pack_panel_area(panel: PanelId, area: DockArea) -> u64 {
    panel.raw() | (area.raw() << 8)
}

fn decode_toggle_left(raw: u64) -> WorkbenchMsg {
    panel_message(raw, DockArea::Left)
}

fn decode_toggle_right(raw: u64) -> WorkbenchMsg {
    panel_message(raw, DockArea::Right)
}

fn decode_toggle_bottom(raw: u64) -> WorkbenchMsg {
    panel_message(raw, DockArea::Bottom)
}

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
