// @author kongweiguang
#![deny(unsafe_code)]

//! First-party `KodeIcon` plus multi-color layered file/folder icon catalog implementing
//! `kpui::render::AssetSource`.

mod builder;
pub(crate) mod file_icons;
mod file_icons_lang;
mod file_icons_repo;
mod folder_icons;
mod monochrome_theme;
pub(crate) mod palette;
pub(crate) mod theme;
mod ui_icons;

#[cfg(test)]
mod bounds_tests;
#[cfg(test)]
mod semantics_tests;
#[cfg(test)]
mod tests;

use kpui::render::{AssetKey, AssetSource, VectorIconData};

use self::ui_icons::{UI_ICON_STROKE_PX, UI_ICON_VIEWBOX_PX};

/// Application-owned namespace tag separating Kode icons from framework icons.
pub(crate) const KODE_ICON_NAMESPACE: u64 = 1;

/// Complete UI, IDE, tool-window, diff, and file-type vector icon catalog owned by `apps/kode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub(crate) enum KodeIcon {
    // Core UI navigation & window controls.
    ChevronUp = 1,
    ChevronDown = 2,
    ChevronLeft = 3,
    ChevronRight = 4,
    ArrowUp = 5,
    ArrowDown = 6,
    ArrowLeft = 7,
    ArrowRight = 8,
    Close = 9,
    Plus = 10,
    Minus = 11,
    MoreHorizontal = 12,
    MoreVertical = 13,
    Search = 14,
    Settings = 15,
    Menu = 16,
    WindowMinimize = 17,
    WindowMaximize = 18,
    WindowRestore = 19,
    WindowClose = 20,
    Folder = 21,
    FolderOpen = 22,
    File = 23,
    Info = 24,
    WarningTriangle = 25,
    ErrorCircle = 26,
    Check = 27,
    // IDE & workbench symbols (kept strictly out of code/kpui).
    NewFile = 28,
    NewFolder = 29,
    Refresh = 30,
    CollapseAll = 31,
    ExpandAll = 32,
    Locate = 33,
    GitCommit = 34,
    GitBranch = 35,
    GitPull = 36,
    GitPush = 37,
    DiffSideBySide = 38,
    DiffTopBottom = 39,
    DiffUnified = 40,
    IgnoreWhitespace = 41,
    GroupByStatus = 42,
    GroupByDir = 43,
    ListFlat = 44,
    Trash = 45,
    Project = 46,
    Terminal = 47,
    Problems = 48,
    Output = 49,
    Plugins = 50,
    Notifications = 51,
    Preview = 52,
    Outline = 53,
    Tag = 54,
    Palette = 55,
    Code = 56,
    Keyboard = 57,
    Sliders = 58,
    Breakpoint = 59,
    MergeConflict = 60,
    // Dedicated context-menu & editing action symbols.
    Cut = 61,
    Copy = 62,
    Paste = 63,
    Rename = 64,
    CopyPath = 65,
    // Wave 6 workbench parity UI icons.
    Pin = 66,
    Undo = 67,
    Redo = 68,
    GitLog = 69,
    PanelLeft = 70,
    PanelBottom = 71,
    Worktree = 72,
    SelectAll = 73,
    SymbolType = 74,
    GoToDef = 75,
    Lightbulb = 76,
}

impl KodeIcon {
    /// Complete list of all `KodeIcon` variants for coverage testing.
    pub(crate) const ALL: [Self; 76] = [
        Self::ChevronUp,
        Self::ChevronDown,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::ArrowUp,
        Self::ArrowDown,
        Self::ArrowLeft,
        Self::ArrowRight,
        Self::Close,
        Self::Plus,
        Self::Minus,
        Self::MoreHorizontal,
        Self::MoreVertical,
        Self::Search,
        Self::Settings,
        Self::Menu,
        Self::WindowMinimize,
        Self::WindowMaximize,
        Self::WindowRestore,
        Self::WindowClose,
        Self::Folder,
        Self::FolderOpen,
        Self::File,
        Self::Info,
        Self::WarningTriangle,
        Self::ErrorCircle,
        Self::Check,
        Self::NewFile,
        Self::NewFolder,
        Self::Refresh,
        Self::CollapseAll,
        Self::ExpandAll,
        Self::Locate,
        Self::GitCommit,
        Self::GitBranch,
        Self::GitPull,
        Self::GitPush,
        Self::DiffSideBySide,
        Self::DiffTopBottom,
        Self::DiffUnified,
        Self::IgnoreWhitespace,
        Self::GroupByStatus,
        Self::GroupByDir,
        Self::ListFlat,
        Self::Trash,
        Self::Project,
        Self::Terminal,
        Self::Problems,
        Self::Output,
        Self::Plugins,
        Self::Notifications,
        Self::Preview,
        Self::Outline,
        Self::Tag,
        Self::Palette,
        Self::Code,
        Self::Keyboard,
        Self::Sliders,
        Self::Breakpoint,
        Self::MergeConflict,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::Rename,
        Self::CopyPath,
        Self::Pin,
        Self::Undo,
        Self::Redo,
        Self::GitLog,
        Self::PanelLeft,
        Self::PanelBottom,
        Self::Worktree,
        Self::SelectAll,
        Self::SymbolType,
        Self::GoToDef,
        Self::Lightbulb,
    ];

    /// Encodes this icon into a stable namespaced 128-bit `AssetKey` for `kpui_render`.
    pub(crate) const fn asset_key(self) -> AssetKey {
        let ns = KODE_ICON_NAMESPACE.to_le_bytes();
        let id = (self as u64).to_le_bytes();
        AssetKey::from_bytes([
            ns[0], ns[1], ns[2], ns[3], ns[4], ns[5], ns[6], ns[7], id[0], id[1], id[2], id[3],
            id[4], id[5], id[6], id[7],
        ])
    }

    /// Returns the open content-addressed `IconSource` for `SlotWriter::icon_source`.
    pub(crate) const fn source(self) -> kpui::render::IconSource {
        kpui::render::IconSource::Vector(self.asset_key())
    }

    /// Decodes a `KodeIcon` from its namespaced `AssetKey`.
    pub(crate) fn from_asset_key(key: AssetKey) -> Option<Self> {
        let bytes = key.as_bytes();
        let ns = u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        if ns != KODE_ICON_NAMESPACE {
            return None;
        }
        let raw_id = u64::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        let disc = u16::try_from(raw_id).ok()?;
        Self::ALL.into_iter().find(|icon| (*icon as u16) == disc)
    }

    /// Returns normalized `16x16` SVG path commands (round cap/join, monochrome tintable).
    pub(crate) const fn path_data(self) -> &'static str {
        ui_icons::path_data(self)
    }
}

impl From<kpui::prelude::IconId> for KodeIcon {
    /// Maps every legacy framework `IconId` onto the unified first-party `KodeIcon` catalog.
    fn from(icon: kpui::prelude::IconId) -> Self {
        use kpui::prelude::IconId;
        match icon {
            IconId::NewFile => Self::NewFile,
            IconId::NewFolder => Self::NewFolder,
            IconId::Refresh => Self::Refresh,
            IconId::CollapseAll => Self::CollapseAll,
            IconId::ExpandAll => Self::ExpandAll,
            IconId::Locate => Self::Locate,
            IconId::ListFlat => Self::ListFlat,
            IconId::Trash => Self::Trash,
            IconId::Settings => Self::Settings,
            IconId::Search => Self::Search,
            IconId::Project => Self::Project,
            IconId::Output => Self::Output,
            IconId::Plugins => Self::Plugins,
            IconId::Notifications => Self::Notifications,
            IconId::Menu => Self::Menu,
            IconId::ChevronDown => Self::ChevronDown,
            IconId::ChevronRight => Self::ChevronRight,
            IconId::ChevronLeft => Self::ChevronLeft,
            IconId::ArrowUp => Self::ArrowUp,
            IconId::ArrowDown => Self::ArrowDown,
            IconId::ArrowLeft => Self::ArrowLeft,
            IconId::ArrowRight => Self::ArrowRight,
            IconId::Close => Self::Close,
            IconId::Plus => Self::Plus,
            IconId::Minus => Self::Minus,
            IconId::MoreHorizontal => Self::MoreHorizontal,
            IconId::MoreVertical => Self::MoreVertical,
            IconId::WindowMinimize => Self::WindowMinimize,
            IconId::WindowMaximize => Self::WindowMaximize,
            IconId::WindowClose => Self::WindowClose,
            IconId::Folder => Self::Folder,
            IconId::FolderOpen => Self::FolderOpen,
            IconId::File => Self::File,
            IconId::Preview => Self::Preview,
            IconId::Tag => Self::Tag,
            IconId::ErrorCircle => Self::ErrorCircle,
            IconId::WarningTriangle => Self::WarningTriangle,
            IconId::Palette => Self::Palette,
            IconId::Code => Self::Code,
            IconId::Keyboard => Self::Keyboard,
            IconId::Info => Self::Info,
            IconId::Sliders => Self::Sliders,
            _ => Self::File,
        }
    }
}

/// `AssetSource` implementation supplying Kode's monochrome UI icons and layered file icons.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KodeAssetSource;

impl AssetSource for KodeAssetSource {
    fn resolve_icon(&self, key: AssetKey) -> Option<VectorIconData> {
        if let Some(icon) = KodeIcon::from_asset_key(key) {
            return Some(
                VectorIconData::monochrome(vec![icon.path_data().to_owned()])
                    .with_viewbox(UI_ICON_VIEWBOX_PX, UI_ICON_VIEWBOX_PX)
                    .with_stroke_width(UI_ICON_STROKE_PX),
            );
        }
        theme::resolve_themed_file_icon(key)
    }
}
