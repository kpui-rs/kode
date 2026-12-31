// @author kongweiguang
#![deny(unsafe_code)]

//! Refined monochrome `16x16` UI chrome vector paths for all 76 `KodeIcon` variants.
//!
//! Chrome icons stay monochrome so `SlotWriter::icon_source` can tint them with the
//! active idle/hover/active/focus foreground token while sharing one uniform stroke weight.
//! Primary horizontal and vertical strokes use even viewbox coordinates so they land on
//! physical pixel boundaries or centers at 100%, 125%, and 150% DPI.

use super::KodeIcon;
use crate::workbench_app::chrome::tokens::{
    FILE_ICON_GRID_PX, FILE_ICON_STROKE_PX, ICON_GRID_PX, ICON_STROKE_PX,
};

/// Canonical `16x16` UI icon grid edge.
pub(crate) const UI_ICON_VIEWBOX_PX: f32 = FILE_ICON_GRID_PX;
/// Uniform UI icon stroke width (`1.3 px` on the `16x16` grid) tuned so toolbars,
/// the topbar, and the Explorer stripe share one optical weight.
pub(crate) const UI_ICON_STROKE_PX: f32 = ICON_STROKE_PX;
const _: () = assert!(
    ICON_GRID_PX > 0.0
        && FILE_ICON_GRID_PX > 0.0
        && FILE_ICON_STROKE_PX > 0.0
        && UI_ICON_STROKE_PX > 0.0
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
        KodeIcon::ChevronUp => "M4 10L8 6L12 10",
        KodeIcon::ChevronDown => "M4 6L8 10L12 6",
        KodeIcon::ChevronLeft => "M10 4L6 8L10 12",
        KodeIcon::ChevronRight => "M6 4L10 8L6 12",
        KodeIcon::ArrowUp => "M8 14V2M4 6L8 2L12 6",
        KodeIcon::ArrowDown => "M8 2V14M4 10L8 14L12 10",
        KodeIcon::ArrowLeft => "M14 8H2M6 4L2 8L6 12",
        KodeIcon::ArrowRight => "M2 8H14M10 4L14 8L10 12",
        KodeIcon::Close | KodeIcon::WindowClose => "M4 4L12 12M12 4L4 12",
        KodeIcon::Plus => "M8 2V14M2 8H14",
        KodeIcon::Minus | KodeIcon::WindowMinimize => "M4 8H12",
        KodeIcon::MoreHorizontal => "M2 8H4M7 8H9M12 8H14",
        KodeIcon::MoreVertical => "M8 2V4M8 7V9M8 12V14",
        KodeIcon::Search => "M6.5 11A4.5 4.5 0 1 0 6.5 2A4.5 4.5 0 0 0 6.5 11Z M9.7 9.7L14 14",
        KodeIcon::Settings => {
            "M6.8 2H9.2L9.5 3.7L10.1 4L11.3 3L13 4.7L12 5.9L12.3 6.5L14 6.8V9.2L12.3 9.5L12 10.1L13 11.3L11.3 13L10.1 12L9.5 12.3L9.2 14H6.8L6.5 12.3L5.9 12L4.7 13L3 11.3L4 10.1L3.7 9.5L2 9.2V6.8L3.7 6.5L4 5.9L3 4.7L4.7 3L5.9 4L6.5 3.7Z M8 10.2A2.2 2.2 0 1 0 8 5.8A2.2 2.2 0 0 0 8 10.2Z"
        }
        KodeIcon::Menu => "M2 4H14M2 8H14M2 12H14",
        KodeIcon::WindowMaximize => "M4 4H12V12H4Z",
        KodeIcon::WindowRestore => "M6 6H12V12H6Z M4 10V4H10",
        _ => "",
    }
}

/// File, status, and every-session editor symbol paths (`21..=40`).
const fn editor_path(icon: KodeIcon) -> &'static str {
    match icon {
        KodeIcon::Folder => {
            "M2 12V6C2 4.9 2.9 4 4 4H6L8 6H12C13.1 6 14 6.9 14 8V12C14 13.1 13.1 14 12 14H4C2.9 14 2 13.1 2 12Z"
        }
        KodeIcon::FolderOpen => {
            "M2 12V6C2 4.9 2.9 4 4 4H6L8 6H12C13.1 6 14 6.9 14 8V10 M2 12L4 10H14L12 14H4C2.9 14 2 13.1 2 12Z"
        }
        KodeIcon::File => "M4 2H10L12 4V14H4Z M10 2V4H12",
        KodeIcon::Info => "M8 14A6 6 0 1 0 8 2A6 6 0 0 0 8 14Z M8 7V11M8 4.5V5",
        KodeIcon::WarningTriangle => "M8 2L14 14H2Z M8 6V10M8 12V12.4",
        KodeIcon::ErrorCircle => "M8 14A6 6 0 1 0 8 2A6 6 0 0 0 8 14Z M6 6L10 10M10 6L6 10",
        KodeIcon::Check => "M3 8L6.5 12L13 4",
        KodeIcon::NewFile => "M4 2H10L12 4V14H4Z M10 2V4H12 M8 8V12M6 10H10",
        KodeIcon::NewFolder => {
            "M2 12V6C2 4.9 2.9 4 4 4H6L8 6H12C13.1 6 14 6.9 14 8V12C14 13.1 13.1 14 12 14H4C2.9 14 2 13.1 2 12Z M8 8V12M6 10H10"
        }
        KodeIcon::Refresh => "M13.2 8A5.2 5.2 0 1 1 11.4 4.0 M11.6 1.8L11.4 4.0L9.2 3.8",
        KodeIcon::CollapseAll => "M3 3L8 7L13 3 M3 13L8 9L13 13",
        KodeIcon::ExpandAll => "M3 7L8 3L13 7 M3 9L8 13L13 9",
        KodeIcon::Locate => "M8 13A5 5 0 1 0 8 3A5 5 0 0 0 8 13Z M8 2V4M8 12V14M2 8H4M12 8H14",
        KodeIcon::GitCommit => "M2 8H3M13 8H14 M8 13A5 5 0 1 0 8 3A5 5 0 0 0 8 13Z",
        KodeIcon::GitBranch => {
            "M4 6V10 M12 6V8C12 9.2 10.8 10 9.6 10H4 M4 6A2 2 0 1 0 4 2A2 2 0 0 0 4 6Z M4 14A2 2 0 1 0 4 10A2 2 0 0 0 4 14Z M12 6A2 2 0 1 0 12 2A2 2 0 0 0 12 6Z"
        }
        KodeIcon::GitPull => "M2 2H14 M8 4V14 M3 9L8 14L13 9",
        KodeIcon::GitPush => "M2 14H14 M8 2V12 M3 7L8 2L13 7",
        KodeIcon::DiffSideBySide => "M2 2H14V14H2Z M8 2V14",
        KodeIcon::DiffTopBottom => "M2 2H14V14H2Z M2 8H14",
        KodeIcon::DiffUnified => "M2 2H14V14H2Z M4 4H12M4 8H12M4 12H12",
        _ => "",
    }
}

/// Tool-window, palette, editing action, and workbench utility symbol paths (`41..=76`).
const fn tool_path(icon: KodeIcon) -> &'static str {
    match icon {
        KodeIcon::IgnoreWhitespace => "M2 4H10M2 8H8M2 12H6 M11 8L14 12M14 8L11 12",
        KodeIcon::GroupByStatus => "M2 4H9M2 8H10M2 12H7M14 4V12",
        KodeIcon::GroupByDir => {
            "M2 12V6C2 4.9 2.9 4 4 4H6L8 6H12C13.1 6 14 6.9 14 8V12C14 13.1 13.1 14 12 14H4C2.9 14 2 13.1 2 12Z M4 8H12M4 10H10"
        }
        KodeIcon::ListFlat => "M2 4H4M7 4H14M2 8H4M7 8H14M2 12H4M7 12H14",
        KodeIcon::Trash => "M2 4H14 M6 2H10 M4 6V14H12V6 M8 8V12",
        KodeIcon::Project => {
            "M2 12V6C2 4.9 2.9 4 4 4H6L8 6H12C13.1 6 14 6.9 14 8V12C14 13.1 13.1 14 12 14H4C2.9 14 2 13.1 2 12Z M5 10H11"
        }
        KodeIcon::Terminal => "M2 4H14V12H2Z M5 7L7 8.5L5 10 M9 10H11",
        KodeIcon::Problems => "M8 2L14 14H2Z M8 6V10M8 12V12.4",
        KodeIcon::Output => "M2 4H14V12H2Z M4 6H11M4 8H9M4 10H7",
        KodeIcon::Plugins => {
            "M6 2V6M10 2V6 M4 6H12V9C12 11.2 10.2 13 8 13C5.8 13 4 11.2 4 9V6Z M8 13V14"
        }
        KodeIcon::Notifications => {
            "M8 2C5.8 2 4 3.8 4 6V9L2 12H14L12 9V6C12 3.8 10.2 2 8 2Z M6 14H10"
        }
        KodeIcon::Preview => {
            "M2 8C4 4.8 6 4 8 4C10 4 12 4.8 14 8C12 11.2 10 12 8 12C6 12 4 11.2 2 8Z M8 9.5A1.5 1.5 0 1 0 8 6.5A1.5 1.5 0 0 0 8 9.5Z"
        }
        KodeIcon::Outline => "M2 4H8 M2 8H3M4 8H14 M2 12H3M4 12H12",
        KodeIcon::Tag => "M2 8L8 2H14V8L8 14Z M11 4A1 1 0 1 0 11 6A1 1 0 0 0 11 4Z",
        KodeIcon::Palette => {
            "M8 2C4.7 2 2 4.7 2 8C2 11.3 4.7 14 8 14C9.3 14 10 13.2 10 12C10 10.8 11 10 12 10C13.2 10 14 9 14 7.2C14 4.2 11.3 2 8 2Z M5 8A1 1 0 1 0 5 6A1 1 0 0 0 5 8Z M7.5 5A1 1 0 1 0 7.5 3A1 1 0 0 0 7.5 5Z M10.5 5.5A1 1 0 1 0 10.5 3.5A1 1 0 0 0 10.5 5.5Z"
        }
        KodeIcon::Code => "M6 4L2 8L6 12 M10 4L14 8L10 12 M9 3L7 13",
        KodeIcon::Keyboard => "M2 4H14V12H2Z M4 6H5M7 6H8M10 6H11 M5 10H11",
        KodeIcon::Sliders => "M2 4H14M2 8H14M2 12H14 M6 2V6M10 6V10M4 10V14",
        KodeIcon::Breakpoint => "M8 12A4 4 0 1 0 8 4A4 4 0 0 0 8 12Z",
        KodeIcon::MergeConflict => "M4 2V14 M12 2V14 M4 8C6 8 8 5 12 5 M4 8C6 8 8 11 12 11",
        KodeIcon::Cut => {
            "M6 12A2 2 0 1 0 2 12A2 2 0 1 0 6 12Z M14 12A2 2 0 1 0 10 12A2 2 0 1 0 14 12Z M5.4 10.6L12 2 M10.6 10.6L4 2"
        }
        KodeIcon::Copy => "M4 10H2V2H10V4 M6 6H14V14H6Z",
        KodeIcon::Paste => "M4 4H12V14H4Z M6 2H10V4H6Z M6 8H10M6 10H10",
        KodeIcon::Rename => "M3 13L4 9L11 2L14 5L7 12Z M9.5 3.5L12.5 6.5 M2 14H14",
        KodeIcon::CopyPath => {
            "M6.5 9.5L9.5 6.5 M6 5L8 3C9.4 1.6 11.6 1.6 13 3C14.4 4.4 14.4 6.6 13 8L11 10 M10 11L8 13C6.6 14.4 4.4 14.4 3 13C1.6 11.6 1.6 9.4 3 8L5 6"
        }
        KodeIcon::Pin => "M6 2H10L9 6L12 8H4L7 6Z M8 8V14",
        KodeIcon::Undo => "M6 2L2 6L6 10 M2 6H10C12.2 6 14 7.8 14 10C14 12.2 12.2 14 10 14H6",
        KodeIcon::Redo => "M10 2L14 6L10 10 M14 6H6C3.8 6 2 7.8 2 10C2 12.2 3.8 14 6 14H10",
        KodeIcon::GitLog => "M2.5 8A5.5 5.5 0 1 0 4.5 3.7L2 6 M2 2V6H6 M8 6V8L10 10",
        KodeIcon::PanelLeft => "M2 2H14V14H2Z M6 2V14",
        KodeIcon::PanelBottom => "M2 2H14V14H2Z M2 10H14",
        KodeIcon::Worktree => {
            "M2 8H6 M6 8L10 4H14 M6 8L10 12H14 M12 2L14 4L12 6 M12 10L14 12L12 14"
        }
        KodeIcon::SelectAll => {
            "M2 4V2H4 M6 2H10 M12 2H14V4 M14 6V10 M14 12V14H12 M10 14H6 M4 14H2V12 M2 10V6 M6 6H10V10H6Z"
        }
        KodeIcon::SymbolType => "M2 2H14V14H2Z M6 6H10 M8 6V12",
        KodeIcon::GoToDef => "M10 2H14V14H10 M2 8H10 M6 4L10 8L6 12",
        KodeIcon::Lightbulb => "M6 10.2C4.2 9.4 3.2 7.8 3.2 6.0C3.2 3.7 5.3 2 8 2C10.7 2 12.8 3.7 12.8 6.0C12.8 7.8 11.8 9.4 10 10.2V12H6Z M6 14H10",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One straight horizontal or vertical primary stroke extracted from a path.
    struct AxisSegment {
        horizontal: bool,
        constant: f32,
        length: f32,
    }

    /// Lightweight absolute SVG tokenizer shared only by icon geometry tests.
    struct PathCursor<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> PathCursor<'a> {
        fn new(path: &'a str) -> Self {
            Self {
                bytes: path.as_bytes(),
                pos: 0,
            }
        }

        fn skip_separators(&mut self) {
            while self
                .bytes
                .get(self.pos)
                .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b',')
            {
                self.pos += 1;
            }
        }

        fn next_command(&mut self) -> Option<u8> {
            self.skip_separators();
            let byte = *self.bytes.get(self.pos)?;
            if byte.is_ascii_alphabetic() {
                self.pos += 1;
                Some(byte)
            } else {
                None
            }
        }

        fn number(&mut self) -> f32 {
            self.skip_separators();
            let start = self.pos;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            while self
                .bytes
                .get(self.pos)
                .is_some_and(|byte| byte.is_ascii_digit())
            {
                self.pos += 1;
            }
            if self.bytes.get(self.pos) == Some(&b'.') {
                self.pos += 1;
                while self
                    .bytes
                    .get(self.pos)
                    .is_some_and(|byte| byte.is_ascii_digit())
                {
                    self.pos += 1;
                }
            }
            let text = core::str::from_utf8(&self.bytes[start..self.pos])
                .unwrap_or_else(|error| panic!("non UTF-8 path number: {error}"));
            text.parse::<f32>()
                .unwrap_or_else(|error| panic!("invalid path number {text:?}: {error}"))
        }

        fn flag(&mut self) -> f32 {
            self.skip_separators();
            let byte = self.bytes.get(self.pos).copied().unwrap_or(b'0');
            self.pos += 1;
            if byte == b'1' { 1.0 } else { 0.0 }
        }
    }

    /// Extracts axis-aligned straight segments and every numeric coordinate token.
    #[allow(
        clippy::too_many_lines,
        reason = "Single compact path scanner keeps command state in one place"
    )]
    fn scan_path(path: &str) -> (Vec<AxisSegment>, Vec<f32>) {
        let mut cursor = PathCursor::new(path);
        let mut numbers = Vec::new();
        let mut segments = Vec::new();
        let mut current = (0.0_f32, 0.0_f32);
        let mut start = current;
        let mut command = 0_u8;
        let mut record = |from: (f32, f32), to: (f32, f32)| {
            let dx = to.0 - from.0;
            let dy = to.1 - from.1;
            if (dx.abs() <= f32::EPSILON) != (dy.abs() <= f32::EPSILON) && dx.abs() + dy.abs() > 0.0
            {
                segments.push(AxisSegment {
                    horizontal: dy.abs() <= f32::EPSILON,
                    constant: if dx.abs() <= f32::EPSILON {
                        from.0
                    } else {
                        from.1
                    },
                    length: dx.abs() + dy.abs(),
                });
            }
        };
        while cursor.pos < path.len() {
            cursor.skip_separators();
            if cursor.pos >= path.len() {
                break;
            }
            if let Some(next) = cursor.next_command() {
                command = next;
                if command == b'Z' || command == b'z' {
                    record(current, start);
                    current = start;
                    command = 0;
                    continue;
                }
            } else if command == 0 {
                panic!("path starts without a command: {path}");
            }
            assert!(
                command.is_ascii_uppercase(),
                "paths must use absolute commands only: {path}"
            );
            match command {
                b'M' | b'L' => {
                    let x = cursor.number();
                    let y = cursor.number();
                    numbers.extend([x, y]);
                    let point = (x, y);
                    if command == b'M' {
                        start = point;
                    } else {
                        record(current, point);
                    }
                    current = point;
                }
                b'H' => {
                    let x = cursor.number();
                    numbers.push(x);
                    let point = (x, current.1);
                    record(current, point);
                    current = point;
                }
                b'V' => {
                    let y = cursor.number();
                    numbers.push(y);
                    let point = (current.0, y);
                    record(current, point);
                    current = point;
                }
                b'C' => {
                    let mut values = [0.0_f32; 6];
                    for value in &mut values {
                        *value = cursor.number();
                        numbers.push(*value);
                    }
                    current = (values[4], values[5]);
                }
                b'A' => {
                    let rx = cursor.number();
                    let ry = cursor.number();
                    let rotation = cursor.number();
                    let large = cursor.flag();
                    let sweep = cursor.flag();
                    let x = cursor.number();
                    let y = cursor.number();
                    numbers.extend([rx, ry, rotation, large, sweep, x, y]);
                    current = (x, y);
                }
                _ => panic!("unsupported command {} in {path}", command as char),
            }
        }
        (segments, numbers)
    }

    /// Ensures all 76 UI icons begin with `M` and use only supported path commands.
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
            let (_, numbers) = scan_path(path);
            assert!(
                numbers.iter().all(|value| value.is_finite()),
                "{icon:?} contains non-finite coordinates"
            );
            assert!(
                numbers.iter().all(|value| (0.0..=16.0).contains(value)),
                "{icon:?} escapes the 16x16 viewbox: {numbers:?}"
            );
        }
    }

    /// Primary horizontal and vertical strokes snap to physical pixels at 100/125/150% DPI.
    #[test]
    fn primary_axis_strokes_use_even_grid_coordinates() {
        for icon in KodeIcon::ALL {
            let (segments, _) = scan_path(path_data(icon));
            for segment in segments {
                let axis = if segment.horizontal { "y" } else { "x" };
                assert!(
                    segment.constant.fract().abs() <= f32::EPSILON
                        && (segment.constant as i32) % 2 == 0,
                    "{icon:?} {axis}={} must be an even integer for 100/125/150% pixel snapping",
                    segment.constant
                );
                assert!(
                    segment.length > 0.0,
                    "{icon:?} emitted a degenerate primary stroke"
                );
            }
        }
    }

    /// The Settings glyph is a closed 8-tooth cogwheel with an inner circular hole.
    #[test]
    fn settings_icon_is_a_closed_cogwheel_not_sun_rays() {
        let settings = path_data(KodeIcon::Settings);
        assert!(
            settings.contains('Z'),
            "Settings outer cogwheel must be closed"
        );
        assert!(
            settings.contains('A'),
            "Settings inner bore must be circular"
        );
        assert_eq!(
            settings.matches('M').count(),
            2,
            "only outer gear + inner hole"
        );
        assert!(settings.contains("H9.2") && settings.contains("V9.2"));
    }

    /// The redesigned Project glyph is a rounded original silhouette distinct from Folder.
    #[test]
    fn project_icon_is_rounded_unique_and_monochrome() {
        let project = path_data(KodeIcon::Project);
        assert!(
            project.contains('C'),
            "Project icon must use rounded curves"
        );
        assert_ne!(project, path_data(KodeIcon::Folder));
        assert!(path_data(KodeIcon::Folder).contains('C'));
        assert_eq!(KodeIcon::Project.path_data(), project);
        assert_eq!(UI_ICON_STROKE_PX, 1.3);
        assert_eq!(UI_ICON_VIEWBOX_PX, 16.0);
    }
}
