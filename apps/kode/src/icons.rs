// @author kongweiguang
#![deny(unsafe_code)]

//! First-party `KodeIcon` and themed `16x16` file-type icon catalog implementing `kpui::render::AssetSource`.

pub(crate) mod file_icons;
pub(crate) mod theme;

use kpui::render::{AssetKey, AssetSource, VectorIconData};

use crate::workbench_app::chrome::tokens::{ICON_GRID_PX, KODE_ICON_ALIGNED_STROKE_PX};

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
}

impl KodeIcon {
    /// Complete list of all `KodeIcon` variants for coverage testing.
    pub(crate) const ALL: [Self; 60] = [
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

    /// Returns normalized 24x24 SVG path commands (`STROKE = 1.25 px`, round cap/join).
    pub(crate) const fn path_data(self) -> &'static str {
        match self {
            Self::ChevronUp => "M6 15L12 9L18 15",
            Self::ChevronDown => "M6 9L12 15L18 9",
            Self::ChevronLeft => "M15 6L9 12L15 18",
            Self::ChevronRight => "M9 6L15 12L9 18",
            Self::ArrowUp => "M12 19V5M6 11L12 5L18 11",
            Self::ArrowDown => "M12 5V19M6 13L12 19L18 13",
            Self::ArrowLeft => "M19 12H5M11 6L5 12L11 18",
            Self::ArrowRight => "M5 12H19M13 6L19 12L13 18",
            Self::Close | Self::WindowClose => "M7 7L17 17M17 7L7 17",
            Self::Plus => "M12 5V19M5 12H19",
            Self::Minus | Self::WindowMinimize => "M6 12H18",
            Self::MoreHorizontal => "M5 12H6M11.5 12H12.5M18 12H19",
            Self::MoreVertical => "M12 5V6M12 11.5V12.5M12 18V19",
            Self::Search => "M11 18A7 7 0 1 1 11 4A7 7 0 0 1 11 18ZM16 16L20 20",
            Self::Settings => "M12 15A3 3 0 1 0 12 9A3 3 0 0 0 12 15ZM12 3V5M12 19V21M3 12H5M19 12H21",
            Self::Menu => "M4 7H20M4 12H20M4 17H20",
            Self::WindowMaximize => "M7 7H17V17H7Z",
            Self::WindowRestore => "M8 10H16V18H8ZM10 10V7H18V15H16",
            Self::Folder | Self::Project => "M3 7H10L12 9H21V19H3Z",
            Self::FolderOpen => "M3 7H10L12 9H20V12M3 19L5 12H21L19 19Z",
            Self::File => "M6 3H14L19 8V21H6ZM14 3V8H19",
            Self::Info => "M12 21A9 9 0 1 0 12 3A9 9 0 0 0 12 21ZM12 11V16M12 8V8.5",
            Self::WarningTriangle => "M12 4L21 19H3ZM12 10V14M12 16.5V17",
            Self::ErrorCircle => "M12 21A9 9 0 1 0 12 3A9 9 0 0 0 12 21ZM9 9L15 15M15 9L9 15",
            Self::Check => "M5 13L10 18L19 7",
            Self::NewFile => "M6 3H14L19 8V21H6ZM12 12V18M9 15H15",
            Self::NewFolder => "M3 7H10L12 9H21V19H3ZM12 12V16M10 14H14",
            Self::Refresh => "M19 12A7 7 0 1 1 17 7M19 4V8H15",
            Self::CollapseAll => "M6 9L12 5L18 9M6 15L12 19L18 15",
            Self::ExpandAll => "M6 10L12 4L18 10M6 14L12 20L18 14",
            Self::Locate => "M12 20A8 8 0 1 0 12 4A8 8 0 0 0 12 20ZM12 2V5M12 19V22M2 12H5M19 12H22",
            Self::GitCommit => "M4 12H9M15 12H20M12 15A3 3 0 1 0 12 9A3 3 0 0 0 12 15Z",
            Self::GitBranch => "M7 5V19M17 7V10A5 5 0 0 1 12 15H7",
            Self::GitPull => "M7 5V19M17 19V9M14 12L17 9L20 12",
            Self::GitPush => "M12 19V6M7 11L12 6L17 11M6 4H18",
            Self::DiffSideBySide => "M4 5H20V19H4ZM12 5V19",
            Self::DiffTopBottom => "M4 5H20V19H4ZM4 12H20",
            Self::DiffUnified => "M5 7H19M5 12H19M5 17H19",
            Self::IgnoreWhitespace => "M5 9H19M5 15H13M16 13L20 17M20 13L16 17",
            Self::GroupByStatus => "M4 6H12M4 12H16M4 18H10M18 6V18",
            Self::GroupByDir => "M3 6H9L11 8H21V18H3ZM7 13H17",
            Self::ListFlat => "M4 7H20M4 12H20M4 17H20",
            Self::Trash => "M5 7H19M9 7V4H15V7M7 7L8 20H16L17 7",
            Self::Terminal => "M4 6H20V18H4ZM8 10L11 12L8 14M13 14H16",
            Self::Problems => "M12 4L21 19H3ZM12 10V14M12 16.5V17",
            Self::Output => "M4 6H20V18H4ZM8 10H16M8 14H14",
            Self::Plugins => "M8 4H12V8H16V12H20V16H16V20H8V16H4V8H8Z",
            Self::Notifications => "M12 4A5 5 0 0 1 17 9V15L19 17H5L7 15V9A5 5 0 0 1 12 4ZM10 19H14",
            Self::Preview => "M3 12C5.5 7.5 8.5 6 12 6C15.5 6 18.5 7.5 21 12C18.5 16.5 15.5 18 12 18C8.5 18 5.5 16.5 3 12ZM12 14A2 2 0 1 0 12 10A2 2 0 0 0 12 14Z",
            Self::Outline => "M4 6H10M8 12H20M8 18H16M4 12H5M4 18H5",
            Self::Tag => "M4 12L12 4H20V12L12 20ZM16 8H16.5",
            Self::Palette => "M12 3A9 9 0 1 0 21 12C21 10 19 9 17 9H15A2 2 0 0 1 13 7V5",
            Self::Code => "M9 7L4 12L9 17M15 7L20 12L15 17M13 5L11 19",
            Self::Keyboard => "M3 7H21V17H3ZM7 10H8M11 10H12M15 10H16M7 14H17",
            Self::Sliders => "M4 7H20M4 12H20M4 17H20M8 5V9M16 10V14M10 15V19",
            Self::Breakpoint => "M12 17A5 5 0 1 0 12 7A5 5 0 0 0 12 17Z",
            Self::MergeConflict => "M6 5V19M18 5V19M6 12C10 12 14 8 18 8M6 12C10 12 14 16 18 16",
        }
    }
}

/// `AssetSource` implementation supplying Kode's 24x24 stroke icons to `kpui_render`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KodeAssetSource;

impl AssetSource for KodeAssetSource {
    fn resolve_icon(&self, key: AssetKey) -> Option<VectorIconData> {
        if let Some(icon) = KodeIcon::from_asset_key(key) {
            return Some(
                VectorIconData::monochrome(vec![icon.path_data().to_owned()])
                    .with_viewbox(ICON_GRID_PX, ICON_GRID_PX)
                    .with_stroke_width(KODE_ICON_ALIGNED_STROKE_PX),
            );
        }
        theme::resolve_themed_file_icon(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms all 60 `KodeIcon` variants round-trip with stroke weight matching `1.5px / 16px`.
    #[test]
    fn kode_asset_source_resolves_every_icon_on_canonical_grid() {
        let source = KodeAssetSource;
        for icon in KodeIcon::ALL {
            let key = icon.asset_key();
            assert_eq!(KodeIcon::from_asset_key(key), Some(icon));
            let resolved = source.resolve_icon(key).expect("icon must resolve");
            assert_eq!(resolved.viewbox(), [24.0, 24.0]);
            let ratio = resolved.stroke_width() / resolved.viewbox()[0];
            assert!((ratio - (1.5 / 16.0)).abs() < 1e-4);
            assert!(!resolved.paths().is_empty());
            assert!(resolved.paths()[0].starts_with('M'));
        }
        assert!(source.resolve_icon(AssetKey::from_bytes([99; 16])).is_none());
    }
}
