// @author kongweiguang
#![deny(unsafe_code)]

//! File-type and special-folder icon taxonomy shared by Explorer, tabs, and theme providers.

pub(crate) use super::file_icons_repo::classify_entry_icon;

/// Semantic entry shape replacing boolean flags at icon classification call sites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryKind {
    File,
    FolderCollapsed,
    FolderExpanded,
}

/// Complete file-type and folder icon taxonomy rendered in Explorer and Editor Tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub(crate) enum FileIconKind {
    // Source & markup languages.
    Rust = 1,
    Toml = 2,
    Markdown = 3,
    Json = 4,
    TypeScript = 5,
    TypeScriptReact = 6,
    JavaScript = 7,
    JavaScriptReact = 8,
    Python = 9,
    C = 10,
    Cpp = 11,
    Shell = 12,
    Yaml = 13,
    Html = 14,
    Css = 15,
    Sql = 16,
    Go = 17,
    Jvm = 18,
    Text = 19,
    // Repository, package, config, binary & default files.
    Git = 20,
    Cargo = 21,
    Lock = 22,
    License = 23,
    Env = 24,
    Docker = 25,
    Config = 26,
    Binary = 27,
    GenericFile = 28,
    // Standard & special folders (closed / open pairs).
    Folder = 29,
    FolderOpen = 30,
    FolderSrc = 31,
    FolderSrcOpen = 32,
    FolderTests = 33,
    FolderTestsOpen = 34,
    FolderGitHub = 35,
    FolderGitHubOpen = 36,
    FolderDocs = 37,
    FolderDocsOpen = 38,
    FolderCrates = 39,
    FolderCratesOpen = 40,
    // Additional language, format, and media file variants.
    Xml = 41,
    Proto = 42,
    Graphql = 43,
    Image = 44,
    Archive = 45,
    Ruby = 46,
    Lua = 47,
    Vue = 48,
    // Additional special-folder closed / open pairs.
    FolderApps = 49,
    FolderAppsOpen = 50,
    FolderScripts = 51,
    FolderScriptsOpen = 52,
    FolderConfig = 53,
    FolderConfigOpen = 54,
    FolderAssets = 55,
    FolderAssetsOpen = 56,
    FolderComponents = 57,
    FolderComponentsOpen = 58,
    FolderBuild = 59,
    FolderBuildOpen = 60,
    FolderDeps = 61,
    FolderDepsOpen = 62,
}

impl FileIconKind {
    /// Complete array of all 62 file-type and folder variants for coverage testing.
    pub(crate) const ALL: [Self; 62] = [
        Self::Rust,
        Self::Toml,
        Self::Markdown,
        Self::Json,
        Self::TypeScript,
        Self::TypeScriptReact,
        Self::JavaScript,
        Self::JavaScriptReact,
        Self::Python,
        Self::C,
        Self::Cpp,
        Self::Shell,
        Self::Yaml,
        Self::Html,
        Self::Css,
        Self::Sql,
        Self::Go,
        Self::Jvm,
        Self::Text,
        Self::Git,
        Self::Cargo,
        Self::Lock,
        Self::License,
        Self::Env,
        Self::Docker,
        Self::Config,
        Self::Binary,
        Self::GenericFile,
        Self::Folder,
        Self::FolderOpen,
        Self::FolderSrc,
        Self::FolderSrcOpen,
        Self::FolderTests,
        Self::FolderTestsOpen,
        Self::FolderGitHub,
        Self::FolderGitHubOpen,
        Self::FolderDocs,
        Self::FolderDocsOpen,
        Self::FolderCrates,
        Self::FolderCratesOpen,
        Self::Xml,
        Self::Proto,
        Self::Graphql,
        Self::Image,
        Self::Archive,
        Self::Ruby,
        Self::Lua,
        Self::Vue,
        Self::FolderApps,
        Self::FolderAppsOpen,
        Self::FolderScripts,
        Self::FolderScriptsOpen,
        Self::FolderConfig,
        Self::FolderConfigOpen,
        Self::FolderAssets,
        Self::FolderAssetsOpen,
        Self::FolderComponents,
        Self::FolderComponentsOpen,
        Self::FolderBuild,
        Self::FolderBuildOpen,
        Self::FolderDeps,
        Self::FolderDepsOpen,
    ];

    /// Looks up a variant from its stable `repr(u16)` discriminant.
    pub(crate) fn from_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| (*kind as u16) == id)
    }

    /// Returns whether this variant represents a directory icon.
    pub(crate) const fn is_folder(self) -> bool {
        matches!(
            self,
            Self::Folder
                | Self::FolderOpen
                | Self::FolderSrc
                | Self::FolderSrcOpen
                | Self::FolderTests
                | Self::FolderTestsOpen
                | Self::FolderGitHub
                | Self::FolderGitHubOpen
                | Self::FolderDocs
                | Self::FolderDocsOpen
                | Self::FolderCrates
                | Self::FolderCratesOpen
                | Self::FolderApps
                | Self::FolderAppsOpen
                | Self::FolderScripts
                | Self::FolderScriptsOpen
                | Self::FolderConfig
                | Self::FolderConfigOpen
                | Self::FolderAssets
                | Self::FolderAssetsOpen
                | Self::FolderComponents
                | Self::FolderComponentsOpen
                | Self::FolderBuild
                | Self::FolderBuildOpen
                | Self::FolderDeps
                | Self::FolderDepsOpen
        )
    }
}
