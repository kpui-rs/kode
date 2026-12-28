// @author kongweiguang
#![deny(unsafe_code)]

//! Pluggable icon theme contribution point (`Seti`, `Minimal`, `Lucide`) resolving
//! every file/folder kind to validated multi-color `VectorIconData::layered` descriptors.

use std::sync::atomic::{AtomicU8, Ordering};

use kpui::prelude::StyleId;
use kpui::render::{AssetKey, IconSource, VectorIconData};

use super::file_icons::{EntryKind, FileIconKind, classify_entry_icon};
use super::file_icons_lang::language_descriptor;
use super::file_icons_repo::repo_descriptor;
use super::folder_icons::folder_descriptor;
use super::palette::{IconPalette, IconVariant};
use crate::workbench_app::chrome::ChromeStyles;

/// Namespace bases reserving `0x10..=0x12` for built-in themes in Dark polarity.
const ICON_THEME_NS_SETI: u64 = 0x10;
const ICON_THEME_NS_MINIMAL: u64 = 0x11;
const ICON_THEME_NS_LUCIDE: u64 = 0x12;
/// Stride between the four polarity/contrast variant namespaces.
const ICON_VARIANT_NS_STRIDE: u64 = 0x10;

static ACTIVE_ICON_VARIANT: AtomicU8 = AtomicU8::new(IconVariant::Dark.id());

/// Updates the active icon variant consulted by legacy `asset_key`/`icon_source` callers.
pub(crate) fn set_active_variant(variant: IconVariant) {
    ACTIVE_ICON_VARIANT.store(variant.id(), Ordering::Relaxed);
}

/// Returns the currently active icon variant, defaulting to Dark for invalid atoms.
pub(crate) fn active_variant() -> IconVariant {
    IconVariant::from_id(ACTIVE_ICON_VARIANT.load(Ordering::Relaxed)).unwrap_or(IconVariant::Dark)
}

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

    /// Returns the base `AssetKey` namespace owned by this theme (Dark variant).
    pub(crate) const fn base_namespace(self) -> u64 {
        match self {
            Self::Seti => ICON_THEME_NS_SETI,
            Self::Minimal => ICON_THEME_NS_MINIMAL,
            Self::Lucide => ICON_THEME_NS_LUCIDE,
        }
    }

    /// Encodes `(theme, variant)` into its unique 64-bit namespace tag.
    pub(crate) const fn namespace_for(self, variant: IconVariant) -> u64 {
        self.base_namespace() + (variant.id() as u64) * ICON_VARIANT_NS_STRIDE
    }

    /// Decodes a namespace tag back to `(theme, variant)`.
    pub(crate) const fn from_namespace(ns: u64) -> Option<(Self, IconVariant)> {
        if ns < ICON_THEME_NS_SETI {
            return None;
        }
        let variant_index = ns / ICON_VARIANT_NS_STRIDE - 1;
        let variant = match IconVariant::from_id(variant_index as u8) {
            Some(variant) => variant,
            None => return None,
        };
        let theme = match ns % ICON_VARIANT_NS_STRIDE {
            0 => Self::Seti,
            1 => Self::Minimal,
            2 => Self::Lucide,
            _ => return None,
        };
        Some((theme, variant))
    }

    /// Encodes `(theme, variant, kind)` into a stable 128-bit `AssetKey`.
    pub(crate) const fn asset_key_for(self, kind: FileIconKind, variant: IconVariant) -> AssetKey {
        let ns = self.namespace_for(variant).to_le_bytes();
        let id = (kind as u64).to_le_bytes();
        AssetKey::from_bytes([
            ns[0], ns[1], ns[2], ns[3], ns[4], ns[5], ns[6], ns[7], id[0], id[1], id[2], id[3],
            id[4], id[5], id[6], id[7],
        ])
    }

    /// Encodes `(theme, kind)` using the active theme polarity/contrast variant.
    pub(crate) fn asset_key(self, kind: FileIconKind) -> AssetKey {
        self.asset_key_for(kind, active_variant())
    }

    /// Returns the content-addressed icon source for an explicit variant.
    pub(crate) const fn icon_source_for(
        self,
        kind: FileIconKind,
        variant: IconVariant,
    ) -> IconSource {
        IconSource::Vector(self.asset_key_for(kind, variant))
    }

    /// Returns the open content-addressed [`IconSource`] for the active variant.
    pub(crate) fn icon_source(self, kind: FileIconKind) -> IconSource {
        self.icon_source_for(kind, active_variant())
    }

    /// Resolves the validated layered descriptor for one `(theme, kind, variant)` pair.
    ///
    /// `Seti` stays polychrome layered; `Minimal` and `Lucide` resolve to original
    /// monochrome tintable outlines so their foreground style reaches every file icon.
    pub(crate) fn vector_data_for(
        self,
        kind: FileIconKind,
        variant: IconVariant,
    ) -> VectorIconData {
        if !matches!(self, Self::Seti) {
            return super::monochrome_theme::monochrome_vector_data(self, kind);
        }
        let palette = IconPalette::for_variant(variant);
        let descriptor = if kind.is_folder() {
            folder_descriptor(&palette, kind)
        } else if let Some(descriptor) = language_descriptor(&palette, kind) {
            descriptor
        } else if let Some(descriptor) = repo_descriptor(&palette, kind) {
            descriptor
        } else {
            match repo_descriptor(&palette, FileIconKind::GenericFile) {
                Some(descriptor) => descriptor,
                None => folder_descriptor(&palette, FileIconKind::Folder),
            }
        };
        VectorIconData::layered(descriptor)
    }

    /// Resolves vector geometry for one `(theme, kind)` pair using the active variant.
    pub(crate) fn vector_data(self, kind: FileIconKind) -> VectorIconData {
        self.vector_data_for(kind, active_variant())
    }

    /// Maps `(theme, FileIconKind)` onto a 3-layer Design Token `StyleId` for icon opacity/tint.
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

/// Decodes and resolves a themed layered file-type icon `AssetKey` for `KodeAssetSource`.
pub(crate) fn resolve_themed_file_icon(key: AssetKey) -> Option<VectorIconData> {
    let bytes = key.as_bytes();
    let ns = u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]);
    let (theme, variant) = IconThemeId::from_namespace(ns)?;
    let raw_id = u64::from_le_bytes([
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
    ]);
    let kind = u16::try_from(raw_id)
        .ok()
        .and_then(FileIconKind::from_id)
        .unwrap_or(FileIconKind::GenericFile);
    Some(theme.vector_data_for(kind, variant))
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
        FileIconKind::Rust
        | FileIconKind::Cargo
        | FileIconKind::FolderCrates
        | FileIconKind::FolderCratesOpen => styles.syntax.attribute,
        FileIconKind::Toml
        | FileIconKind::Yaml
        | FileIconKind::Config
        | FileIconKind::FolderConfig
        | FileIconKind::FolderConfigOpen => styles.syntax.type_,
        FileIconKind::Json | FileIconKind::Lock | FileIconKind::Graphql => styles.syntax.number,
        FileIconKind::Markdown
        | FileIconKind::TypeScript
        | FileIconKind::TypeScriptReact
        | FileIconKind::FolderSrc
        | FileIconKind::FolderSrcOpen
        | FileIconKind::FolderApps
        | FileIconKind::FolderAppsOpen => styles.text.accent,
        FileIconKind::JavaScript
        | FileIconKind::JavaScriptReact
        | FileIconKind::Ruby
        | FileIconKind::Vue => styles.syntax.attribute,
        FileIconKind::Python | FileIconKind::Go | FileIconKind::Proto | FileIconKind::Lua => {
            styles.syntax.function
        }
        FileIconKind::C | FileIconKind::Cpp | FileIconKind::Sql | FileIconKind::Xml => {
            styles.syntax.type_
        }
        FileIconKind::Shell
        | FileIconKind::FolderTests
        | FileIconKind::FolderTestsOpen
        | FileIconKind::FolderScripts
        | FileIconKind::FolderScriptsOpen => styles.text.git_a,
        FileIconKind::Html => styles.syntax.string,
        FileIconKind::Css
        | FileIconKind::Jvm
        | FileIconKind::FolderComponents
        | FileIconKind::FolderComponentsOpen => styles.syntax.keyword,
        FileIconKind::Git => styles.text.dim,
        FileIconKind::License | FileIconKind::Docker => styles.text.accent,
        FileIconKind::Env
        | FileIconKind::Image
        | FileIconKind::Archive
        | FileIconKind::Binary
        | FileIconKind::Text
        | FileIconKind::GenericFile
        | FileIconKind::FolderDocs
        | FileIconKind::FolderDocsOpen
        | FileIconKind::FolderAssets
        | FileIconKind::FolderAssetsOpen
        | FileIconKind::FolderBuild
        | FileIconKind::FolderBuildOpen
        | FileIconKind::FolderDeps
        | FileIconKind::FolderDepsOpen
        | FileIconKind::FolderGitHub
        | FileIconKind::FolderGitHubOpen
        | FileIconKind::Folder
        | FileIconKind::FolderOpen => styles.text.muted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms config string and index round-trips with safe fallback to `Seti`.
    #[test]
    fn icon_theme_config_and_index_round_trip() {
        for (idx, theme) in IconThemeId::ALL.into_iter().enumerate() {
            assert_eq!(IconThemeId::from_index(idx as u8), Some(theme));
            assert_eq!(IconThemeId::from_config(theme.as_str()), theme);
        }
        assert_eq!(IconThemeId::from_index(9), None);
        assert_eq!(IconThemeId::from_config("unknown"), IconThemeId::Seti);
        assert_eq!(IconThemeId::from_config("kode-default"), IconThemeId::Seti);
    }

    /// Ensures namespaces uniquely encode theme and variant and decode back losslessly.
    #[test]
    fn namespaces_round_trip_theme_and_variant() {
        for theme in IconThemeId::ALL {
            for variant in IconVariant::ALL {
                let ns = theme.namespace_for(variant);
                assert_eq!(IconThemeId::from_namespace(ns), Some((theme, variant)));
            }
        }
        assert_eq!(IconThemeId::from_namespace(0), None);
        assert_eq!(IconThemeId::from_namespace(0x13), None);
        assert_eq!(IconThemeId::from_namespace(0x50), None);
    }
}
