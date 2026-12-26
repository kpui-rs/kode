// @author kongweiguang
#![deny(unsafe_code)]

//! Pluggable icon theme contribution point (`Seti`, `Minimal`, `Lucide`).
//!
//! Each theme uses its own 64-bit `AssetKey` namespace so switching themes in Settings
//! immediately resolves fresh vector silhouettes with zero restart or stale atlas entries.

use kpui::prelude::StyleId;
use kpui::render::{AssetKey, IconSource, VectorIconData};

use super::file_icons::{EntryKind, FileIconKind, classify_entry_icon};
use crate::workbench_app::chrome::ChromeStyles;
use crate::workbench_app::chrome::tokens::{FILE_ICON_GRID_PX, FILE_ICON_STROKE_PX};

/// Namespace bases reserving `0x10..=0x12` for built-in pluggable icon themes.
const ICON_THEME_NS_SETI: u64 = 0x10;
const ICON_THEME_NS_MINIMAL: u64 = 0x11;
const ICON_THEME_NS_LUCIDE: u64 = 0x12;

/// Built-in icon theme packs selectable from Settings -> Appearance (`workbench.iconTheme`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum IconThemeId {
    #[default]
    Seti,
    Minimal,
    Lucide,
}

impl IconThemeId {
    /// Complete ordered list matching Settings segmented selector indices `0..=2`.
    pub(crate) const ALL: [Self; 3] = [Self::Seti, Self::Minimal, Self::Lucide];

    /// Parses a persisted JSONC string, falling back cleanly to [`Self::Seti`].
    pub(crate) fn from_config(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "minimal" => Self::Minimal,
            "lucide" => Self::Lucide,
            _ => Self::Seti,
        }
    }

    /// Maps a `SettingsH3Action::SetIconTheme(idx)` index into an `IconThemeId`.
    pub(crate) const fn from_index(idx: u8) -> Option<Self> {
        match idx {
            0 => Some(Self::Seti),
            1 => Some(Self::Minimal),
            2 => Some(Self::Lucide),
            _ => None,
        }
    }

    /// Returns the persisted JSONC string identifier.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Seti => "seti",
            Self::Minimal => "minimal",
            Self::Lucide => "lucide",
        }
    }

    /// Returns the unique `AssetKey` namespace owned by this theme.
    pub(crate) const fn namespace(self) -> u64 {
        match self {
            Self::Seti => ICON_THEME_NS_SETI,
            Self::Minimal => ICON_THEME_NS_MINIMAL,
            Self::Lucide => ICON_THEME_NS_LUCIDE,
        }
    }

    /// Decodes a namespace tag back to its owning [`IconThemeId`].
    pub(crate) const fn from_namespace(ns: u64) -> Option<Self> {
        match ns {
            ICON_THEME_NS_SETI => Some(Self::Seti),
            ICON_THEME_NS_MINIMAL => Some(Self::Minimal),
            ICON_THEME_NS_LUCIDE => Some(Self::Lucide),
            _ => None,
        }
    }

    /// Encodes `(theme, FileIconKind)` into a stable 128-bit `AssetKey`.
    pub(crate) const fn asset_key(self, kind: FileIconKind) -> AssetKey {
        let ns = self.namespace().to_le_bytes();
        let id = (kind as u64).to_le_bytes();
        AssetKey::from_bytes([
            ns[0], ns[1], ns[2], ns[3], ns[4], ns[5], ns[6], ns[7], id[0], id[1], id[2], id[3],
            id[4], id[5], id[6], id[7],
        ])
    }

    /// Returns the open content-addressed [`IconSource`] for a themed file or folder icon.
    pub(crate) const fn icon_source(self, kind: FileIconKind) -> IconSource {
        IconSource::Vector(self.asset_key(kind))
    }

    /// Resolves vector path geometry for one `(theme, kind)` pair on the `16x16 / 1.5px` grid.
    pub(crate) fn vector_data(self, kind: FileIconKind) -> VectorIconData {
        let raw_paths = match self {
            Self::Seti => kind.seti_paths(),
            Self::Minimal => kind.minimal_paths(),
            Self::Lucide => kind.lucide_paths(),
        };
        let paths = raw_paths.iter().map(|s| (*s).to_owned()).collect();
        VectorIconData::monochrome(paths)
            .with_viewbox(FILE_ICON_GRID_PX, FILE_ICON_GRID_PX)
            .with_stroke_width(FILE_ICON_STROKE_PX)
    }

    /// Maps `(theme, FileIconKind)` onto a 3-layer Design Token `StyleId` (zero raw RGB colors).
    pub(crate) const fn icon_style(self, styles: &ChromeStyles, kind: FileIconKind) -> StyleId {
        match self {
            Self::Minimal => {
                if matches!(kind, FileIconKind::Git) {
                    styles.text.dim
                } else {
                    styles.text.muted
                }
            }
            Self::Seti => semantic_file_style(styles, kind),
            Self::Lucide => {
                if kind.is_folder() {
                    styles.text.muted
                } else {
                    semantic_file_style(styles, kind)
                }
            }
        }
    }
}

/// Extension trait representing a pluggable file/folder icon theme contribution point.
#[allow(
    dead_code,
    reason = "Open contribution contract for external or user-registered icon themes"
)]
pub(crate) trait IconThemeProvider {
    fn id(&self) -> &'static str;
    fn resolve(&self, kind: FileIconKind) -> VectorIconData;
    fn style_for(&self, styles: &ChromeStyles, kind: FileIconKind) -> StyleId;
}

impl IconThemeProvider for IconThemeId {
    fn id(&self) -> &'static str {
        self.as_str()
    }

    fn resolve(&self, kind: FileIconKind) -> VectorIconData {
        self.vector_data(kind)
    }

    fn style_for(&self, styles: &ChromeStyles, kind: FileIconKind) -> StyleId {
        self.icon_style(styles, kind)
    }
}

/// Decodes and resolves a themed file-type icon `AssetKey` for `KodeAssetSource`.
pub(crate) fn resolve_themed_file_icon(key: AssetKey) -> Option<VectorIconData> {
    let bytes = key.as_bytes();
    let ns = u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]);
    let theme = IconThemeId::from_namespace(ns)?;
    let raw_id = u64::from_le_bytes([
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
    ]);
    let kind = FileIconKind::from_id(u16::try_from(raw_id).ok()?)?;
    Some(theme.vector_data(kind))
}

/// Convenience helper returning both the themed `IconSource` and Design Token `StyleId` for a tree/tab entry.
pub(crate) fn resolve_entry_icon(
    theme_raw: &str,
    styles: &ChromeStyles,
    label: &str,
    entry: EntryKind,
) -> (IconSource, StyleId) {
    let theme = IconThemeId::from_config(theme_raw);
    let kind = classify_entry_icon(label, entry);
    (theme.icon_source(kind), theme.icon_style(styles, kind))
}

/// Maps every file and special folder kind onto semantic Design Token foreground styles.
const fn semantic_file_style(styles: &ChromeStyles, kind: FileIconKind) -> StyleId {
    match kind {
        FileIconKind::Rust | FileIconKind::Cargo => styles.syntax.attribute,
        FileIconKind::Toml | FileIconKind::Yaml | FileIconKind::Config => styles.syntax.type_,
        FileIconKind::Json => styles.syntax.number,
        FileIconKind::Markdown | FileIconKind::TypeScript | FileIconKind::TypeScriptReact => {
            styles.text.accent
        }
        FileIconKind::JavaScript | FileIconKind::JavaScriptReact => styles.syntax.attribute,
        FileIconKind::Python | FileIconKind::Go => styles.syntax.function,
        FileIconKind::C | FileIconKind::Cpp | FileIconKind::Sql => styles.syntax.type_,
        FileIconKind::Shell => styles.text.git_a,
        FileIconKind::Html => styles.syntax.string,
        FileIconKind::Css | FileIconKind::Jvm => styles.syntax.keyword,
        FileIconKind::Git => styles.text.dim,
        FileIconKind::License | FileIconKind::Docker => styles.text.accent,
        FileIconKind::Lock | FileIconKind::Env | FileIconKind::Binary | FileIconKind::Text => {
            styles.text.muted
        }
        FileIconKind::GenericFile => styles.text.muted,
        FileIconKind::FolderSrc | FileIconKind::FolderSrcOpen => styles.text.accent,
        FileIconKind::FolderTests | FileIconKind::FolderTestsOpen => styles.text.git_a,
        FileIconKind::FolderDocs | FileIconKind::FolderDocsOpen => styles.syntax.type_,
        FileIconKind::FolderCrates | FileIconKind::FolderCratesOpen => styles.syntax.attribute,
        FileIconKind::FolderGitHub | FileIconKind::FolderGitHubOpen => styles.text.muted,
        FileIconKind::Folder | FileIconKind::FolderOpen => styles.text.muted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::KodeAssetSource;
    use kpui::render::AssetSource;

    /// Verifies every `(IconThemeId, FileIconKind)` pair parses and rasterizes cleanly at `16px`.
    #[test]
    fn all_themes_resolve_all_file_and_folder_icons_on_16px_grid() {
        let source = KodeAssetSource;
        let mut atlas = kpui::render::IconAtlas::new(
            kpui::render::DEFAULT_ICON_ATLAS_BUDGET_BYTES,
            kpui::render::DEFAULT_POLYCHROME_ICON_BUDGET_BYTES,
        );
        for theme in IconThemeId::ALL {
            for kind in FileIconKind::ALL {
                let key = theme.asset_key(kind);
                let data = source
                    .resolve_icon(key)
                    .unwrap_or_else(|| panic!("missing icon {theme:?}/{kind:?}"));
                assert_eq!(data.viewbox(), [16.0, 16.0]);
                assert!((data.stroke_width() - 1.5).abs() < 1e-4);
                assert!(!data.paths().is_empty());
                for path in data.paths() {
                    assert!(
                        path.starts_with('M'),
                        "path for {theme:?}/{kind:?} must start with M"
                    );
                }
                let cached = atlas
                    .get_or_load(&source, key, 16, 1.0, data.color_mode())
                    .unwrap_or_else(|e| panic!("rasterize failed for {theme:?}/{kind:?}: {e}"));
                assert_eq!((cached.width(), cached.height()), (16, 16));
                assert!(
                    cached.pixels().as_bytes().iter().any(|&b| b > 0),
                    "rasterized icon {theme:?}/{kind:?} must not be blank"
                );
            }
        }
    }

    /// Ensures themes produce distinct `AssetKey`s and cover stem/lock/git/special-folder matching.
    #[test]
    fn themes_have_distinct_keys_and_classify_common_repo_entries() {
        let k_seti = IconThemeId::Seti.asset_key(FileIconKind::Rust);
        let k_min = IconThemeId::Minimal.asset_key(FileIconKind::Rust);
        let k_luc = IconThemeId::Lucide.asset_key(FileIconKind::Rust);
        assert_ne!(k_seti, k_min);
        assert_ne!(k_seti, k_luc);
        assert_ne!(k_min, k_luc);

        assert_eq!(
            classify_entry_icon("Cargo.toml", EntryKind::File),
            FileIconKind::Cargo
        );
        assert_eq!(
            classify_entry_icon("Cargo.lock", EntryKind::File),
            FileIconKind::Lock
        );
        assert_eq!(
            classify_entry_icon("package-lock.json", EntryKind::File),
            FileIconKind::Lock
        );
        assert_eq!(
            classify_entry_icon(".gitignore", EntryKind::File),
            FileIconKind::Git
        );
        assert_eq!(
            classify_entry_icon("Dockerfile.prod", EntryKind::File),
            FileIconKind::Docker
        );
        assert_eq!(
            classify_entry_icon("LICENSE", EntryKind::File),
            FileIconKind::License
        );
        assert_eq!(
            classify_entry_icon(".env.local", EntryKind::File),
            FileIconKind::Env
        );
        assert_eq!(
            classify_entry_icon("src", EntryKind::FolderCollapsed),
            FileIconKind::FolderSrc
        );
        assert_eq!(
            classify_entry_icon("src", EntryKind::FolderExpanded),
            FileIconKind::FolderSrcOpen
        );
        assert_eq!(
            classify_entry_icon("tests", EntryKind::FolderCollapsed),
            FileIconKind::FolderTests
        );
        assert_eq!(
            classify_entry_icon(".github", EntryKind::FolderCollapsed),
            FileIconKind::FolderGitHub
        );
        assert_eq!(
            classify_entry_icon("docs", EntryKind::FolderExpanded),
            FileIconKind::FolderDocsOpen
        );
        assert_eq!(
            classify_entry_icon("crates", EntryKind::FolderCollapsed),
            FileIconKind::FolderCrates
        );
    }

    /// Confirms config string and index round-trips with safe fallback to `Seti`.
    #[test]
    fn icon_theme_config_and_index_round_trip() {
        for (idx, theme) in IconThemeId::ALL.into_iter().enumerate() {
            assert_eq!(IconThemeId::from_index(idx as u8), Some(theme));
            assert_eq!(IconThemeId::from_config(theme.as_str()), theme);
        }
        assert_eq!(IconThemeId::from_index(9), None);
        assert_eq!(IconThemeId::from_config("unknown"), IconThemeId::Seti);
    }
}
