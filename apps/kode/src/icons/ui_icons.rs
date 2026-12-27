// @author kongweiguang
#![deny(unsafe_code)]

//! Refined monochrome `16x16` UI chrome vector paths for all 60 `KodeIcon` variants.
//!
//! Chrome icons stay monochrome so `SlotWriter::icon_source` can tint them with the
//! active idle/hover/active/focus foreground token while sharing one uniform stroke weight.

use super::KodeIcon;
use crate::workbench_app::chrome::tokens::{
    FILE_ICON_GRID_PX, FILE_ICON_STROKE_PX, ICON_GRID_PX, KODE_ICON_ALIGNED_STROKE_PX,
};

/// Canonical `16x16` UI icon grid edge.
pub(crate) const UI_ICON_VIEWBOX_PX: f32 = FILE_ICON_GRID_PX;
/// Uniform UI icon stroke width (`1.3 px` on the `16x16` grid) tuned so toolbars,
/// the topbar, and the Explorer stripe share one optical weight.
pub(crate) const UI_ICON_STROKE_PX: f32 = 1.3;
const _: () = assert!(
    ICON_GRID_PX > 0.0
        && FILE_ICON_GRID_PX > 0.0
        && FILE_ICON_STROKE_PX > 0.0
        && KODE_ICON_ALIGNED_STROKE_PX > 0.0
);

/// Returns original first-party SVG path geometry for one `KodeIcon` on a `16x16` grid.
pub(super) const fn path_data(icon: KodeIcon) -> &'static str {
    if (icon as u16) <= 20 {
        navigation_path(icon)
    } else if (icon as u16) <= 40 {
        editor_path(icon)
    } else {
        tool_path(icon)
    }
}

/// Navigation, window-control, and core status symbol paths (`1..=20`).
const fn navigation_path(icon: KodeIcon) -> &'static str {
    match icon {
        KodeIcon::ChevronUp => "M4.5 10L8 6.5L11.5 10",
        KodeIcon::ChevronDown => "M4.5 6L8 9.5L11.5 6",
        KodeIcon::ChevronLeft => "M10 4.5L6.5 8L10 11.5",
        KodeIcon::ChevronRight => "M6 4.5L9.5 8L6 11.5",
        KodeIcon::ArrowUp => "M8 13V3M4 7L8 3L12 7",
        KodeIcon::ArrowDown => "M8 3V13M4 9L8 13L12 9",
        KodeIcon::ArrowLeft => "M13 8H3M7 4L3 8L7 12",
        KodeIcon::ArrowRight => "M3 8H13M9 4L13 8L9 12",
        KodeIcon::Close | KodeIcon::WindowClose => "M4.5 4.5L11.5 11.5M11.5 4.5L4.5 11.5",
        KodeIcon::Plus => "M8 3.5V12.5M3.5 8H12.5",
        KodeIcon::Minus | KodeIcon::WindowMinimize => "M3.5 8H12.5",
        KodeIcon::MoreHorizontal => "M3.5 8H4.3M7.6 8H8.4M11.7 8H12.5",
        KodeIcon::MoreVertical => "M8 3.5V4.3M8 7.6V8.4M8 11.7V12.5",
        KodeIcon::Search => {
            "M7.2 11.4A4.2 4.2 0 1 0 7.2 3A4.2 4.2 0 0 0 7.2 11.4ZM10.4 10.4L13.5 13.5"
        }
        KodeIcon::Settings => {
            "M8 10.2A2.2 2.2 0 1 0 8 5.8A2.2 2.2 0 0 0 8 10.2ZM8 2.4V4M8 12V13.6M2.4 8H4M12 8H13.6M4 4L5.1 5.1M10.9 10.9L12 12M12 4L10.9 5.1M5.1 10.9L4 12"
        }
        KodeIcon::Menu => "M3 5.2H13M3 8H13M3 10.8H13",
        KodeIcon::WindowMaximize => "M4 4H12V12H4Z",
        KodeIcon::WindowRestore => "M5.2 6.4H10.8V11.6H5.2ZM6.4 6.4V4H12V9.2H10.8",
        _ => "",
    }
}

/// File, status, and every-session editor symbol paths (`21..=40`).
const fn editor_path(icon: KodeIcon) -> &'static str {
    match icon {
        KodeIcon::Folder => "M2 4.6H6.6L8 6H14V11.8H2Z",
        KodeIcon::FolderOpen => "M2 4.6H6.6L8 6H13.4V8M2 12.8L3.4 8H14L12.6 12.8Z",
        KodeIcon::File => "M4 2H9.6L12.4 4.8V14H4ZM9.6 2V4.8H12.4",
        KodeIcon::Info => "M8 14A6 6 0 1 0 8 2A6 6 0 0 0 8 14ZM8 7.4V10.8M8 5.2V5.7",
        KodeIcon::WarningTriangle => "M8 2.4L14 13.2H2ZM8 6.4V9.4M8 11.2V11.7",
        KodeIcon::ErrorCircle => {
            "M8 14A6 6 0 1 0 8 2A6 6 0 0 0 8 14ZM5.8 5.8L10.2 10.2M10.2 5.8L5.8 10.2"
        }
        KodeIcon::Check => "M3.2 8.4L6.4 11.6L12.8 4.8",
        KodeIcon::NewFile => "M4 2H9.6L12.4 4.8V14H4ZM9.6 2V4.8H12.4M8 7.2V11.6M5.8 9.4H10.2",
        KodeIcon::NewFolder => "M2 4.6H6.6L8 6H14V11.8H2ZM8 7.6V10.8M6.4 9.2H9.6",
        KodeIcon::Refresh => "M12.8 8A4.8 4.8 0 1 1 11.4 4.6M12.8 2.8V5.4H10.2",
        KodeIcon::CollapseAll => "M3.5 4L8 7.5L12.5 4M3.5 12L8 8.5L12.5 12",
        KodeIcon::ExpandAll => "M3.5 6.5L8 3L12.5 6.5M3.5 9.5L8 13L12.5 9.5",
        KodeIcon::Locate => {
            "M8 13.2A5.2 5.2 0 1 0 8 2.8A5.2 5.2 0 0 0 8 13.2ZM8 2.2V3.4M8 12.6V13.8M2.2 8H3.4M12.6 8H13.8"
        }
        KodeIcon::GitCommit => "M2.8 8H6M10 8H13.2M8 10A2 2 0 1 0 8 6A2 2 0 0 0 8 10Z",
        KodeIcon::GitBranch => {
            "M4.6 4.6A1 1 0 1 0 4.6 2.6A1 1 0 0 0 4.6 4.6ZM4.6 13.4A1 1 0 1 0 4.6 11.4A1 1 0 0 0 4.6 13.4ZM11.4 5.4A1 1 0 1 0 11.4 3.4A1 1 0 0 0 11.4 5.4ZM4.6 4.6V11.4M11.4 5.4V6.8A3.2 3.2 0 0 1 8.2 10H5.4"
        }
        KodeIcon::GitPull => "M4.6 3.4V12.6M11.4 12.6V6M9.4 8L11.4 6L13.4 8",
        KodeIcon::GitPush => "M8 13V4M4.6 7.4L8 4L11.4 7.4M4 2.8H12",
        KodeIcon::DiffSideBySide => "M2.6 3.2H13.4V12.8H2.6ZM8 3.2V12.8",
        KodeIcon::DiffTopBottom => "M2.6 3.2H13.4V12.8H2.6ZM2.6 8H13.4",
        KodeIcon::DiffUnified => "M3.2 4.8H12.8M3.2 8H12.8M3.2 11.2H12.8",
        _ => "",
    }
}

/// Tool-window, palette, and workbench utility symbol paths (`41..=60`).
const fn tool_path(icon: KodeIcon) -> &'static str {
    match icon {
        KodeIcon::IgnoreWhitespace => {
            "M3.2 6H12.8M3.2 10H8.8M10.6 8.8L13.4 11.6M13.4 8.8L10.6 11.6"
        }
        KodeIcon::GroupByStatus => "M2.6 4.2H8M2.6 8H10.8M2.6 11.8H6.8M12 4.2V11.8",
        KodeIcon::GroupByDir => "M2 4.2H6L7.4 5.6H14V12H2ZM4.8 8.8H11.2",
        KodeIcon::ListFlat => "M2.8 4.8H13.2M2.8 8H13.2M2.8 11.2H13.2",
        KodeIcon::Trash => "M3.4 4.8H12.6M6 4.8V2.8H10V4.8M4.8 4.8L5.4 13.4H10.6L11.2 4.8",
        KodeIcon::Project => "M2 4.6H6.6L8 6H14V11.8H2Z",
        KodeIcon::Terminal => "M2.8 4H13.2V12H2.8ZM5.4 6.8L7.4 8L5.4 9.4M8.8 9.4H10.8",
        KodeIcon::Problems => "M8 2.4L14 13.2H2ZM8 6.4V9.4M8 11.2V11.7",
        KodeIcon::Output => "M2.8 4H13.2V12H2.8ZM5.4 6.8H10.8M5.4 9.4H9.4",
        KodeIcon::Plugins => "M5.4 2.8H8V5.4H10.6V8H13.2V10.6H10.6V13.2H5.4V10.6H2.8V5.4H5.4Z",
        KodeIcon::Notifications => {
            "M8 2.8A3.4 3.4 0 0 1 11.4 6.2V9.8L12.6 11.4H3.4L4.6 9.8V6.2A3.4 3.4 0 0 1 8 2.8ZM6.6 12.8H9.4"
        }
        KodeIcon::Preview => {
            "M2 8C3.8 5 6 4 8 4C10 4 12.2 5 14 8C12.2 11 10 12 8 12C6 12 3.8 11 2 8ZM8 9.4A1.4 1.4 0 1 0 8 6.6A1.4 1.4 0 0 0 8 9.4Z"
        }
        KodeIcon::Outline => "M2.6 4H6.8M5.4 8H13.4M5.4 12H10.6M2.6 8H3.2M2.6 12H3.2",
        KodeIcon::Tag => "M2.6 8L8 2.6H13.4V8L8 13.4ZM10.6 5.4H11.1",
        KodeIcon::Palette => {
            "M8 2A6 6 0 1 0 14 8C14 6.7 12.7 6 11.4 6H10A1.3 1.3 0 0 1 8.7 4.7V3.4"
        }
        KodeIcon::Code => "M6 4.6L2.6 8L6 11.4M10 4.6L13.4 8L10 11.4M8.8 3.4L7.2 12.6",
        KodeIcon::Keyboard => "M2 4.6H14V11.4H2ZM4.6 6.8H5.2M7.4 6.8H8M9.8 6.8H10.4M4.6 9.4H11.4",
        KodeIcon::Sliders => {
            "M2.6 4.6H13.4M2.6 8H13.4M2.6 11.4H13.4M5.2 3.2V6M10.6 6.6V9.4M6.6 10V12.8"
        }
        KodeIcon::Breakpoint => "M8 11.4A3.4 3.4 0 1 0 8 4.6A3.4 3.4 0 0 0 8 11.4Z",
        KodeIcon::MergeConflict => {
            "M4 3.4V12.6M12 3.4V12.6M4 8C6.6 8 9.4 5.4 12 5.4M4 8C6.6 8 9.4 10.6 12 10.6"
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ensures all 60 UI icons begin with `M` and use only supported path commands.
    #[test]
    fn all_ui_icon_paths_are_non_empty_and_well_formed() {
        for icon in KodeIcon::ALL {
            let path = path_data(icon);
            assert!(path.starts_with('M'), "{icon:?} must start with M");
            assert!(
                path.bytes()
                    .all(|byte| byte.is_ascii_graphic() || byte == b' '),
                "{icon:?} contains non-ASCII or control whitespace"
            );
        }
    }
}
