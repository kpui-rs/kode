// @author kongweiguang
#![deny(unsafe_code)]

//! Original monochrome file/folder glyph mapping for the `Minimal` and `Lucide` icon themes.
//!
//! Both line themes reuse the first-party `16x16` UI path catalog so themed file icons keep
//! the same stroke weight as chrome icons and tint through the active `StyleId` foreground.

use kpui::render::VectorIconData;

use super::KodeIcon;
use super::file_icons::FileIconKind;
use super::theme::IconThemeId;
use super::ui_icons::{UI_ICON_STROKE_PX, UI_ICON_VIEWBOX_PX, path_data};

/// Resolves a themed monochrome glyph and wraps it in validated tintable vector data.
pub(super) fn monochrome_vector_data(theme: IconThemeId, kind: FileIconKind) -> VectorIconData {
    let icon = monochrome_icon(theme, kind);
    VectorIconData::monochrome(vec![path_data(icon).to_owned()])
        .with_viewbox(UI_ICON_VIEWBOX_PX, UI_ICON_VIEWBOX_PX)
        .with_stroke_width(UI_ICON_STROKE_PX)
}

/// Maps one file/folder taxonomy entry to a first-party monochrome outline glyph.
fn monochrome_icon(theme: IconThemeId, kind: FileIconKind) -> KodeIcon {
    if kind.is_folder() {
        return match kind {
            FileIconKind::FolderOpen
            | FileIconKind::FolderSrcOpen
            | FileIconKind::FolderTestsOpen
            | FileIconKind::FolderGitHubOpen
            | FileIconKind::FolderDocsOpen
            | FileIconKind::FolderCratesOpen
            | FileIconKind::FolderAppsOpen
            | FileIconKind::FolderScriptsOpen
            | FileIconKind::FolderConfigOpen
            | FileIconKind::FolderAssetsOpen
            | FileIconKind::FolderComponentsOpen
            | FileIconKind::FolderBuildOpen
            | FileIconKind::FolderDepsOpen => KodeIcon::FolderOpen,
            _ => KodeIcon::Folder,
        };
    }
    if theme == IconThemeId::Minimal {
        return KodeIcon::File;
    }
    match kind {
        FileIconKind::Git => KodeIcon::GitBranch,
        FileIconKind::Shell => KodeIcon::Terminal,
        FileIconKind::Image => KodeIcon::Preview,
        FileIconKind::Archive | FileIconKind::Binary => KodeIcon::Output,
        FileIconKind::License => KodeIcon::Tag,
        FileIconKind::Toml
        | FileIconKind::Yaml
        | FileIconKind::Json
        | FileIconKind::Config
        | FileIconKind::Env => KodeIcon::Sliders,
        FileIconKind::Rust
        | FileIconKind::TypeScript
        | FileIconKind::TypeScriptReact
        | FileIconKind::JavaScript
        | FileIconKind::JavaScriptReact
        | FileIconKind::Python
        | FileIconKind::C
        | FileIconKind::Cpp
        | FileIconKind::Sql
        | FileIconKind::Go
        | FileIconKind::Jvm
        | FileIconKind::Html
        | FileIconKind::Css
        | FileIconKind::Xml
        | FileIconKind::Proto
        | FileIconKind::Graphql
        | FileIconKind::Ruby
        | FileIconKind::Lua
        | FileIconKind::Vue => KodeIcon::Code,
        FileIconKind::Cargo | FileIconKind::Lock | FileIconKind::Docker => KodeIcon::Sliders,
        _ => KodeIcon::File,
    }
}
