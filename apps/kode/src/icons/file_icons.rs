// @author kongweiguang
#![deny(unsafe_code)]

//! Language, config, lockfile, Git, and special-folder vector icon catalog (`16x16`, `1.5px` stroke).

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
}

impl FileIconKind {
    /// Complete array of all 40 file-type and folder variants for coverage testing.
    pub(crate) const ALL: [Self; 40] = [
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
    ];

    /// Looks up a variant from its stable `repr(u16)` discriminant.
    pub(crate) fn from_id(id: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| (*kind as u16) == id)
    }

    /// Returns whether this variant represents a directory icon.
    pub(crate) const fn is_folder(self) -> bool {
        (self as u16) >= (Self::Folder as u16)
    }

    /// Returns Seti-inspired bold geometric SVG path data (`16x16` grid, `M/L/H/V/C/S/A/Z` only).
    pub(crate) const fn seti_paths(self) -> &'static [&'static str] {
        if let Some(paths) = self.seti_language_paths() {
            return paths;
        }
        self.seti_repo_and_folder_paths()
    }

    const fn seti_language_paths(self) -> Option<&'static [&'static str]> {
        Some(match self {
            // Rust gear ring + R stem.
            Self::Rust => &[
                "M8 2.2V3.5M8 12.5V13.8M2.2 8H3.5M12.5 8H13.8M3.9 3.9L4.8 4.8M11.2 11.2L12.1 12.1M12.1 3.9L11.2 4.8M4.8 11.2L3.9 12.1",
                "M8 12A4 4 0 1 0 8 4A4 4 0 0 0 8 12Z",
                "M6.5 9.8V6.2H8.5C9.5 6.2 9.5 8 8.5 8H6.5M8.1 8L9.6 9.8",
            ],
            // Cargo crate box + center strap.
            Self::Cargo => &[
                "M8 2L13.5 5V11L8 14L2.5 11V5Z",
                "M2.5 5L8 8L13.5 5M8 8V14",
            ],
            // TOML square brackets around T.
            Self::Toml => &[
                "M4.5 2.5H2.5V13.5H4.5M11.5 2.5H13.5V13.5H11.5",
                "M5.5 5.2H10.5M8 5.2V11.2",
            ],
            // Markdown rounded badge with M and down arrow.
            Self::Markdown => &[
                "M1.8 3.6H14.2V12.4H1.8Z",
                "M3.9 9.9V6.1L5.9 8.3L7.9 6.1V9.9M11.1 5.9V9.9M9.7 8.5L11.1 9.9L12.5 8.5",
            ],
            // JSON curly braces.
            Self::Json => &[
                "M6 2.8C4.4 2.8 4 3.8 4 5.4V6.6C4 7.4 3.2 8 2.4 8C3.2 8 4 8.6 4 9.4V10.6C4 12.2 4.4 13.2 6 13.2",
                "M10 2.8C11.6 2.8 12 3.8 12 5.4V6.6C12 7.4 12.8 8 13.6 8C12.8 8 12 8.6 12 9.4V10.6C12 12.2 11.6 13.2 10 13.2",
            ],
            // TypeScript square frame + TS monogram.
            Self::TypeScript => &[
                "M2.2 2.2H13.8V13.8H2.2Z",
                "M4.5 6.8H8.3M6.4 6.8V11.5M12 7.3C11.2 6.6 9.8 6.8 9.8 7.8C9.8 8.9 12 8.8 12 10.1C12 11.4 10.3 11.6 9.5 10.9",
            ],
            // TSX React atom arcs + angled bar.
            Self::TypeScriptReact | Self::JavaScriptReact => &[
                "M8 9.1A1.1 1.1 0 1 0 8 6.9A1.1 1.1 0 0 0 8 9.1Z",
                "M2.2 8C2.2 6.2 4.8 4.8 8 4.8C11.2 4.8 13.8 6.2 13.8 8C13.8 9.8 11.2 11.2 8 11.2C4.8 11.2 2.2 9.8 2.2 8Z",
                "M5.1 3C6.6 2.1 9.1 3.7 10.7 6.5C12.3 9.2 12.4 12.1 10.9 13C9.4 13.9 6.9 12.3 5.3 9.5C3.7 6.8 3.6 3.9 5.1 3Z",
            ],
            // JavaScript square frame + JS monogram.
            Self::JavaScript => &[
                "M2.2 2.2H13.8V13.8H2.2Z",
                "M6.8 6.8V10.4C6.8 11.6 5.2 11.8 4.4 10.8M11.8 7.3C11 6.6 9.6 6.8 9.6 7.8C9.6 8.9 11.8 8.8 11.8 10.1C11.8 11.4 10.1 11.6 9.3 10.9",
            ],
            // Python dual interlocking snakes.
            Self::Python => &[
                "M5 5.2V3.8C5 2.7 6.1 2.2 8 2.2C9.9 2.2 11 2.7 11 3.8V6.8C11 7.6 10.2 8 9.2 8H5.8C4 8 2.6 9 2.6 10.6C2.6 12.1 3.8 12.8 5 12.8",
                "M11 10.8V12.2C11 13.3 9.9 13.8 8 13.8C6.1 13.8 5 13.3 5 12.2V9.2C5 8.4 5.8 8 6.8 8H10.2C12 8 13.4 7 13.4 5.4C13.4 3.9 12.2 3.2 11 3.2",
            ],
            // C open circle.
            Self::C => &[
                "M11.9 4.8C10.9 3.4 9.5 2.8 8 2.8C5 2.8 2.8 5.1 2.8 8C2.8 10.9 5 13.2 8 13.2C9.5 13.2 10.9 12.6 11.9 11.2",
            ],
            // C++ open circle + twin pluses.
            Self::Cpp => &[
                "M8.4 4.8C7.6 3.5 6.4 2.9 5.2 2.9C3.2 2.9 1.9 5.1 1.9 8C1.9 10.9 3.2 13.1 5.2 13.1C6.4 13.1 7.6 12.5 8.4 11.2",
                "M9.4 8H11.8M10.6 6.8V9.2M12.5 8H14.5M13.5 7V9",
            ],
            // Shell prompt >_.
            Self::Shell => &[
                "M2.5 2.8H13.5V13.2H2.5Z",
                "M5 6L7.6 8L5 10M8.6 10H11.5",
            ],
            // YAML stacked hierarchy bars.
            Self::Yaml => &["M3 3.5H13M3 7H8.5M6.5 10.2H13M6.5 13H11.5"],
            // HTML angle tags </>.
            Self::Html => &[
                "M5.5 4.8L2.2 8L5.5 11.2M10.5 4.8L13.8 8L10.5 11.2M9.2 3.2L6.8 12.8",
            ],
            // CSS hash symbol #.
            Self::Css => &["M3.5 6H12.8M3.2 10H12.5M6.8 3L5.2 13M10.8 3L9.2 13"],
            // SQL database cylinder.
            Self::Sql => &[
                "M3 4.5C3 3.2 5.2 2.4 8 2.4C10.8 2.4 13 3.2 13 4.5C13 5.8 10.8 6.6 8 6.6C5.2 6.6 3 5.8 3 4.5Z",
                "M3 4.5V11.5C3 12.8 5.2 13.6 8 13.6C10.8 13.6 13 12.8 13 11.5V4.5",
                "M3 8C3 9.3 5.2 10.1 8 10.1C10.8 10.1 13 9.3 13 8",
            ],
            // Go minimalist speed lines + O.
            Self::Go => &[
                "M2.2 6.2H5.2M1.8 8.5H4.8M2.5 10.8H5.5",
                "M9.8 12.2A4.2 4.2 0 1 0 9.8 3.8A4.2 4.2 0 0 0 9.8 12.2Z",
                "M9.8 8H13.8",
            ],
            // JVM cup + steam.
            Self::Jvm => &[
                "M3.5 7.2H11.5V10.8C11.5 12.4 10.1 13.5 7.5 13.5C4.9 13.5 3.5 12.4 3.5 10.8Z",
                "M11.5 8H12.6C13.8 8 13.8 10.6 12.6 10.6H11.5M5.8 4.8V3M8.8 4.8V2.5",
            ],
            // Text lines document.
            Self::Text => &[
                "M3.5 2.2H10.2L12.8 4.8V13.8H3.5ZM10.2 2.2V4.8H12.8",
                "M5.8 8H10.5M5.8 10.8H9.2",
            ],
            _ => return None,
        })
    }

    const fn seti_repo_and_folder_paths(self) -> &'static [&'static str] {
        match self {
            Self::Git => &[
                "M8 2L14 8L8 14L2 8Z",
                "M6.4 5.8V10.2M9.6 6.8V8.2C9.6 9 8.9 9.4 8 9.4H6.4",
            ],
            Self::Lock => &[
                "M3.8 7.5H12.2V13.5H3.8Z",
                "M5.4 7.5V5.2C5.4 3.6 6.6 2.5 8 2.5C9.4 2.5 10.6 3.6 10.6 5.2V7.5",
                "M8 10V11.2",
            ],
            Self::License => &[
                "M8 2L13 4V8.2C13 11.2 10.7 13 8 14C5.3 13 3 11.2 3 8.2V4Z",
                "M6 8.2L7.5 9.8L10.4 6.6",
            ],
            Self::Env => &[
                "M6 12A3.2 3.2 0 1 0 6 5.6A3.2 3.2 0 0 0 6 12Z",
                "M9.2 8.8H13.8M12 8.8V11.2M13.8 8.8V10.5",
            ],
            Self::Docker => &[
                "M2.2 8.2H13.8C13.6 11.4 11.4 13.2 8 13.2C4.6 13.2 2.4 11.4 2.2 8.2Z",
                "M4.5 5.4H6.8V8.2H4.5ZM6.8 5.4H9.1V8.2H6.8ZM9.1 5.4H11.4V8.2H9.1ZM6.8 3H9.1V5.4H6.8Z",
            ],
            Self::Config => &[
                "M2.5 4.5H13.5M2.5 8H13.5M2.5 11.5H13.5",
                "M5.5 3V6M10.5 6.5V9.5M7 10V13",
            ],
            Self::Binary => &[
                "M3 2.5H13V13.5H3Z",
                "M5.5 5.5H7V7.5H5.5ZM9.2 5.5H10.5V7.5H9.2ZM5.8 9.2V11.2M9.2 9.2H10.7V11.2H9.2Z",
            ],
            Self::GenericFile => &["M3.5 2H9.8L12.8 5V14H3.5ZM9.8 2V5H12.8"],
            Self::FolderOpen => &["M2 4H6.5L8 5.6H13.2V7.6M2 13L3.6 7.6H14.2L12.6 13Z"],
            Self::FolderSrc => &["M2 3.8H6.5L8 5.4H14V13H2Z", "M6.5 7.8L4.8 9.4L6.5 11M9.5 7.8L11.2 9.4L9.5 11"],
            Self::FolderSrcOpen => &["M2 4H6.5L8 5.6H13.2V7.4M2 13L3.6 7.4H14.2L12.6 13Z", "M6.8 9L5.4 10.3L6.8 11.6M9.6 9L11 10.3L9.6 11.6"],
            Self::FolderTests => &["M2 3.8H6.5L8 5.4H14V13H2Z", "M5.5 9.4L7.4 11.2L10.8 7.6"],
            Self::FolderTestsOpen => &["M2 4H6.5L8 5.6H13.2V7.4M2 13L3.6 7.4H14.2L12.6 13Z", "M6 10.3L7.5 11.7L10.5 8.8"],
            Self::FolderGitHub => &["M2 3.8H6.5L8 5.4H14V13H2Z", "M6.3 7.5V11.2M9.8 7.8V9C9.8 9.7 9.1 10.1 8 10.1H6.3"],
            Self::FolderGitHubOpen => &["M2 4H6.5L8 5.6H13.2V7.4M2 13L3.6 7.4H14.2L12.6 13Z", "M6.5 8.8V11.6M9.8 9V9.9C9.8 10.5 9.1 10.8 8.2 10.8H6.5"],
            Self::FolderDocs => &["M2 3.8H6.5L8 5.4H14V13H2Z", "M5.2 8.4H10.8M5.2 10.6H9.2"],
            Self::FolderDocsOpen => &["M2 4H6.5L8 5.6H13.2V7.4M2 13L3.6 7.4H14.2L12.6 13Z", "M5.6 9.5H10.8M5.6 11.4H9.4"],
            Self::FolderCrates => &["M2 3.8H6.5L8 5.4H14V13H2Z", "M8 7L10.6 8.3V10.7L8 12L5.4 10.7V8.3Z"],
            Self::FolderCratesOpen => &["M2 4H6.5L8 5.6H13.2V7.4M2 13L3.6 7.4H14.2L12.6 13Z", "M8.2 8.6L10.4 9.6V11.3L8.2 12.2L6 11.3V9.6Z"],
            _ => &["M2 3.8H6.5L8 5.4H14V13H2Z"],
        }
    }

    /// Returns minimal uniform outline SVG paths (Zed Minimal aesthetic, `16x16` grid).
    pub(crate) const fn minimal_paths(self) -> &'static [&'static str] {
        match self {
            Self::Folder
            | Self::FolderSrc
            | Self::FolderTests
            | Self::FolderGitHub
            | Self::FolderDocs
            | Self::FolderCrates => &["M2.2 4H6.6L8 5.5H13.8V12.8H2.2Z"],
            Self::FolderOpen
            | Self::FolderSrcOpen
            | Self::FolderTestsOpen
            | Self::FolderGitHubOpen
            | Self::FolderDocsOpen
            | Self::FolderCratesOpen => {
                &["M2.2 4.2H6.6L8 5.7H13V7.6M2.2 12.8L3.8 7.6H14L12.4 12.8Z"]
            }
            Self::Git => &["M8 2.4L13.6 8L8 13.6L2.4 8Z"],
            Self::Lock => &[
                "M4.2 7.6H11.8V13H4.2Z",
                "M5.7 7.6V5.4C5.7 3.9 6.7 2.8 8 2.8C9.3 2.8 10.3 3.9 10.3 5.4V7.6",
            ],
            Self::Markdown | Self::Text | Self::License => &[
                "M3.6 2.2H9.8L12.6 5V13.8H3.6ZM9.8 2.2V5H12.6",
                "M5.8 8.2H10.4M5.8 10.8H9.2",
            ],
            Self::Shell => &["M3.5 5L7 8L3.5 11M8 11H12.5"],
            Self::Html | Self::Css => &["M5.4 5L2.4 8L5.4 11M10.6 5L13.6 8L10.6 11"],
            Self::Json | Self::Toml | Self::Yaml | Self::Config | Self::Cargo => &[
                "M3.6 2.2H9.8L12.6 5V13.8H3.6ZM9.8 2.2V5H12.6",
                "M6 8.8H10.2",
            ],
            _ => &["M3.6 2.2H9.8L12.6 5V13.8H3.6ZM9.8 2.2V5H12.6"],
        }
    }

    /// Returns Lucide-inspired open linear SVG paths (`16x16` grid, `1.5px` stroke).
    pub(crate) const fn lucide_paths(self) -> &'static [&'static str] {
        match self {
            Self::Rust | Self::Cargo | Self::Python | Self::Go | Self::Jvm | Self::C | Self::Cpp => {
                &[
                    "M3.5 2H9.6L12.8 5.2V14H3.5ZM9.6 2V5.2H12.8",
                    "M6.5 8.2L5 9.8L6.5 11.4M9.5 8.2L11 9.8L9.5 11.4",
                ]
            }
            Self::TypeScript
            | Self::TypeScriptReact
            | Self::JavaScript
            | Self::JavaScriptReact
            | Self::Json => &[
                "M3.5 2H9.6L12.8 5.2V14H3.5ZM9.6 2V5.2H12.8",
                "M6.8 8C6 8 5.8 8.6 5.8 9.2C5.8 9.6 5.3 9.8 5 9.8C5.3 9.8 5.8 10 5.8 10.4C5.8 11 6 11.6 6.8 11.6",
                "M9.2 8C10 8 10.2 8.6 10.2 9.2C10.2 9.6 10.7 9.8 11 9.8C10.7 9.8 10.2 10 10.2 10.4C10.2 11 10 11.6 9.2 11.6",
            ],
            Self::Toml | Self::Yaml | Self::Config | Self::Env => Self::Config.seti_paths(),
            Self::Markdown | Self::Text | Self::License => Self::Text.seti_paths(),
            Self::Shell => Self::Shell.seti_paths(),
            Self::Html | Self::Css => Self::Html.seti_paths(),
            Self::Sql => Self::Sql.seti_paths(),
            Self::Git => Self::Git.seti_paths(),
            Self::Lock => Self::Lock.seti_paths(),
            Self::Docker => Self::Docker.seti_paths(),
            Self::Binary => Self::Binary.seti_paths(),
            other => other.seti_paths(),
        }
    }
}

/// Classifies a file or directory label into its exact [`FileIconKind`].
///
/// Follows Zed's stem-first then multi-dot suffix lookup so compound names like
/// `Cargo.toml`, `package-lock.json`, `Dockerfile.prod`, and `.gitignore` map precisely.
pub(crate) fn classify_entry_icon(label: &str, entry: EntryKind) -> FileIconKind {
    let lower = label.to_ascii_lowercase();
    match entry {
        EntryKind::FolderCollapsed => return classify_folder_icon(&lower, false),
        EntryKind::FolderExpanded => return classify_folder_icon(&lower, true),
        EntryKind::File => {}
    }
    if let Some(exact) = classify_exact_filename(&lower) {
        return exact;
    }
    if let Some(dot_prefix) = classify_prefix_filename(&lower) {
        return dot_prefix;
    }
    match lower.rsplit_once('.').map(|(_, ext)| ext) {
        Some("rs") => FileIconKind::Rust,
        Some("toml") => FileIconKind::Toml,
        Some("md" | "mdx" | "markdown") => FileIconKind::Markdown,
        Some("json" | "jsonc" | "json5") => FileIconKind::Json,
        Some("ts" | "mts" | "cts") => FileIconKind::TypeScript,
        Some("tsx") => FileIconKind::TypeScriptReact,
        Some("js" | "mjs" | "cjs") => FileIconKind::JavaScript,
        Some("jsx") => FileIconKind::JavaScriptReact,
        Some("py" | "pyi" | "pyw") => FileIconKind::Python,
        Some("c" | "h") => FileIconKind::C,
        Some("cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx") => FileIconKind::Cpp,
        Some("sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd") => FileIconKind::Shell,
        Some("yml" | "yaml") => FileIconKind::Yaml,
        Some("html" | "htm" | "svg" | "xml") => FileIconKind::Html,
        Some("css" | "scss" | "sass" | "less") => FileIconKind::Css,
        Some("sql") => FileIconKind::Sql,
        Some("go") => FileIconKind::Go,
        Some("java" | "kt" | "kts") => FileIconKind::Jvm,
        Some("txt" | "log" | "rst") => FileIconKind::Text,
        Some("lock") => FileIconKind::Lock,
        Some("env") => FileIconKind::Env,
        Some("ini" | "cfg" | "conf") => FileIconKind::Config,
        Some(
            "exe" | "dll" | "so" | "dylib" | "wasm" | "bin" | "png" | "jpg" | "jpeg" | "ico"
            | "webp" | "woff" | "woff2" | "ttf" | "otf",
        ) => FileIconKind::Binary,
        _ => FileIconKind::GenericFile,
    }
}

fn classify_folder_icon(lower: &str, expanded: bool) -> FileIconKind {
    match (lower, expanded) {
        ("src" | "source", false) => FileIconKind::FolderSrc,
        ("src" | "source", true) => FileIconKind::FolderSrcOpen,
        ("tests" | "test" | "__tests__" | "spec", false) => FileIconKind::FolderTests,
        ("tests" | "test" | "__tests__" | "spec", true) => FileIconKind::FolderTestsOpen,
        (".github" | ".git", false) => FileIconKind::FolderGitHub,
        (".github" | ".git", true) => FileIconKind::FolderGitHubOpen,
        ("docs" | "doc", false) => FileIconKind::FolderDocs,
        ("docs" | "doc", true) => FileIconKind::FolderDocsOpen,
        ("crates" | "packages" | "apps" | "modules", false) => FileIconKind::FolderCrates,
        ("crates" | "packages" | "apps" | "modules", true) => FileIconKind::FolderCratesOpen,
        (_, false) => FileIconKind::Folder,
        (_, true) => FileIconKind::FolderOpen,
    }
}

fn classify_exact_filename(lower: &str) -> Option<FileIconKind> {
    match lower {
        "cargo.toml" => Some(FileIconKind::Cargo),
        "cargo.lock" | "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "uv.lock"
        | "poetry.lock" | "gemfile.lock" | "composer.lock" => Some(FileIconKind::Lock),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" => Some(FileIconKind::Git),
        ".editorconfig" | "makefile" | "cmakelists.txt" | "justfile" | "rust-toolchain.toml" => {
            Some(FileIconKind::Config)
        }
        ".dockerignore" => Some(FileIconKind::Docker),
        _ => None,
    }
}

fn classify_prefix_filename(lower: &str) -> Option<FileIconKind> {
    if lower.starts_with(".git") {
        return Some(FileIconKind::Git);
    }
    if lower.starts_with(".env") {
        return Some(FileIconKind::Env);
    }
    if lower.starts_with("dockerfile") || lower.starts_with("docker-compose") {
        return Some(FileIconKind::Docker);
    }
    if lower.starts_with("license")
        || lower.starts_with("copying")
        || lower.starts_with("notice")
    {
        return Some(FileIconKind::License);
    }
    None
}
