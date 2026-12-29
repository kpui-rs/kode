// @author kongweiguang
#![deny(unsafe_code)]

//! `ExpUI` flat-vector repo, config, media, and generic file icons plus Explorer classification.
//!
//! Avoids bulky gray paper-sheet rectangles behind emblems so every file reads cleanly at 16px.

use kpui::render::{IconLayer, LayeredIconDescriptor};

use super::builder::{descriptor, fcircle, frect, poly, scircle, seg, srect};
use super::file_icons::{EntryKind, FileIconKind};
use super::palette::IconPalette;

/// Resolves a repository/config/media/generic descriptor, returning `None` for other kinds.
pub(super) fn repo_descriptor(
    palette: &IconPalette,
    kind: FileIconKind,
) -> Option<LayeredIconDescriptor> {
    let layers = scm_repo_layers(palette, kind).or_else(|| misc_repo_layers(palette, kind))?;
    Some(descriptor(layers))
}

/// SCM, package, license, environment, and Docker repository file emblems.
fn scm_repo_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Git => vec![
            // Rotated Git diamond scaled slightly wider so its visual area matches square glyphs.
            poly(
                &[[8.0, 1.7], [14.3, 8.0], [8.0, 14.3], [1.7, 8.0]],
                palette.git,
            ),
            seg(6.8, 4.7, 6.8, 11.3, 1.2, palette.glyph_dark),
            seg(6.8, 7.6, 10.5, 6.4, 1.2, palette.glyph_dark),
            fcircle(6.8, 4.8, 1.05, palette.glyph_dark),
            fcircle(6.8, 11.2, 1.05, palette.glyph_dark),
            fcircle(10.5, 6.4, 1.05, palette.glyph_dark),
        ],
        FileIconKind::Cargo => vec![
            // Compact crate silhouette in warm Rust copper.
            frect(2.4, 5.0, 11.2, 8.4, 1.5, palette.rust_hi),
            frect(1.9, 3.3, 12.2, 2.5, 1.0, palette.rust),
            seg(8.0, 3.6, 8.0, 13.0, 1.25, palette.rust),
            seg(2.7, 8.8, 13.3, 8.8, 1.15, palette.rust),
        ],
        FileIconKind::Lock => vec![
            // Clean padlock with rounded shackle.
            srect(4.7, 2.1, 6.6, 6.8, 3.1, 1.45, palette.lock),
            frect(3.0, 7.0, 10.0, 6.8, 1.8, palette.lock),
            fcircle(8.0, 9.8, 1.05, palette.glyph_dark),
            seg(8.0, 10.2, 8.0, 11.9, 1.15, palette.glyph_dark),
        ],
        FileIconKind::License => vec![
            // Calm teal shield with check stroke.
            poly(
                &[
                    [8.0, 2.0],
                    [13.4, 4.1],
                    [12.3, 10.4],
                    [8.0, 14.0],
                    [3.7, 10.4],
                    [2.6, 4.1],
                ],
                palette.license,
            ),
            seg(5.4, 8.1, 7.2, 10.0, 1.35, palette.glyph_dark),
            seg(7.2, 10.0, 10.8, 6.1, 1.35, palette.glyph_dark),
        ],
        FileIconKind::Env => vec![
            // Clean balanced violet key glyph centered inside the 16x16 grid.
            scircle(5.3, 6.2, 3.1, 1.45, palette.env),
            seg(7.6, 8.4, 13.0, 13.2, 1.5, palette.env),
            seg(10.0, 10.6, 12.2, 8.4, 1.35, palette.env),
            seg(11.9, 12.3, 13.9, 10.3, 1.35, palette.env),
        ],
        FileIconKind::Docker => vec![
            // Clean whale hull + stacked container blocks.
            frect(1.9, 8.4, 12.2, 4.8, 2.2, palette.docker),
            frect(3.8, 5.5, 2.4, 2.2, 0.4, palette.tsx),
            frect(6.8, 5.5, 2.4, 2.2, 0.4, palette.tsx),
            frect(6.8, 2.9, 2.4, 2.2, 0.4, palette.docker),
            fcircle(11.3, 10.2, 0.72, palette.glyph_dark),
        ],
        _ => return None,
    };
    Some(layers)
}

/// Config, image, archive, binary, and generic document emblems.
fn misc_repo_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Config => vec![
            // Minimal horizontal equalizer sliders.
            seg(2.2, 4.2, 13.8, 4.2, 1.35, palette.config),
            seg(2.2, 8.0, 13.8, 8.0, 1.35, palette.config),
            seg(2.2, 11.8, 13.8, 11.8, 1.35, palette.config),
            fcircle(5.4, 4.2, 1.5, palette.glyph_light),
            fcircle(10.6, 8.0, 1.5, palette.glyph_light),
            fcircle(6.8, 11.8, 1.5, palette.glyph_light),
        ],
        FileIconKind::Image => vec![
            // Square rounded photo frame with warm sun (top-left) and layered mountain peaks.
            srect(2.1, 2.1, 11.8, 11.8, 2.0, 1.3, palette.image),
            fcircle(5.6, 5.4, 1.35, palette.javascript),
            poly(
                &[[6.6, 12.6], [10.3, 7.2], [13.2, 12.6]],
                palette.components,
            ),
            poly(&[[2.8, 12.6], [6.3, 8.2], [9.8, 12.6]], palette.license),
        ],
        FileIconKind::Archive => vec![
            // Boxed archive with central zipper ticks.
            srect(2.6, 2.6, 10.8, 10.8, 1.8, 1.35, palette.archive),
            seg(8.0, 2.9, 8.0, 13.1, 1.2, palette.archive),
            seg(6.2, 5.4, 9.8, 5.4, 1.1, palette.javascript),
            seg(6.2, 8.0, 9.8, 8.0, 1.1, palette.javascript),
            seg(6.2, 10.6, 9.8, 10.6, 1.1, palette.javascript),
        ],
        FileIconKind::Binary => vec![
            // Crisp `01` monospace emblem balanced to match sibling file icon heights.
            srect(2.3, 3.3, 5.4, 9.4, 2.7, 1.35, palette.binary),
            seg(11.4, 3.4, 11.4, 12.6, 1.45, palette.binary),
            seg(9.4, 5.1, 11.4, 3.4, 1.35, palette.binary),
            seg(9.4, 12.6, 13.4, 12.6, 1.35, palette.binary),
        ],
        FileIconKind::GenericFile => vec![
            // Clean stroke-only folded-corner file outline (ExpUI standard).
            srect(2.8, 2.0, 10.4, 12.0, 1.6, 1.3, palette.generic),
            seg(9.2, 2.1, 9.2, 5.6, 1.15, palette.generic),
            seg(9.2, 5.6, 13.1, 5.6, 1.15, palette.generic),
            seg(5.0, 8.2, 10.8, 8.2, 1.1, palette.text),
            seg(5.0, 10.8, 8.8, 10.8, 1.1, palette.text),
        ],
        _ => return None,
    };
    Some(layers)
}

/// Classifies a file or directory label into its exact [`FileIconKind`].
///
/// Uses stem-first exact matching for well-known repository filenames, then dot-prefix
/// matching (`Dockerfile.*`, `.env.*`), then the final extension.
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
    if let Some(prefix) = classify_prefix_filename(&lower) {
        return prefix;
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
        Some("html" | "htm") => FileIconKind::Html,
        Some("css" | "scss" | "sass" | "less") => FileIconKind::Css,
        Some("sql") => FileIconKind::Sql,
        Some("go") => FileIconKind::Go,
        Some("java" | "kt" | "kts") => FileIconKind::Jvm,
        Some("xml" | "xsd" | "xsl" | "xslt") => FileIconKind::Xml,
        Some("proto") => FileIconKind::Proto,
        Some("graphql" | "gql") => FileIconKind::Graphql,
        Some("txt" | "log" | "rst") => FileIconKind::Text,
        Some("lock") => FileIconKind::Lock,
        Some("env") => FileIconKind::Env,
        Some("ini" | "cfg" | "conf") => FileIconKind::Config,
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg") => {
            FileIconKind::Image
        }
        Some("zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar") => FileIconKind::Archive,
        Some(
            "exe" | "dll" | "so" | "dylib" | "wasm" | "bin" | "o" | "a" | "woff" | "woff2" | "ttf"
            | "otf",
        ) => FileIconKind::Binary,
        Some("rb") => FileIconKind::Ruby,
        Some("lua") => FileIconKind::Lua,
        Some("vue") => FileIconKind::Vue,
        _ => FileIconKind::GenericFile,
    }
}

/// Maps lowercased folder names to their closed or expanded special-folder variant.
fn classify_folder_icon(lower: &str, expanded: bool) -> FileIconKind {
    match (lower, expanded) {
        ("src" | "source", false) => FileIconKind::FolderSrc,
        ("src" | "source", true) => FileIconKind::FolderSrcOpen,
        ("tests" | "test" | "__tests__" | "spec" | "specs", false) => FileIconKind::FolderTests,
        ("tests" | "test" | "__tests__" | "spec" | "specs", true) => FileIconKind::FolderTestsOpen,
        (".github" | ".git", false) => FileIconKind::FolderGitHub,
        (".github" | ".git", true) => FileIconKind::FolderGitHubOpen,
        ("docs" | "doc" | "documentation", false) => FileIconKind::FolderDocs,
        ("docs" | "doc" | "documentation", true) => FileIconKind::FolderDocsOpen,
        ("crates" | "packages" | "modules", false) => FileIconKind::FolderCrates,
        ("crates" | "packages" | "modules", true) => FileIconKind::FolderCratesOpen,
        ("apps" | "app", false) => FileIconKind::FolderApps,
        ("apps" | "app", true) => FileIconKind::FolderAppsOpen,
        ("scripts" | "script" | "bin", false) => FileIconKind::FolderScripts,
        ("scripts" | "script" | "bin", true) => FileIconKind::FolderScriptsOpen,
        ("config" | "configs" | ".vscode" | ".idea", false) => FileIconKind::FolderConfig,
        ("config" | "configs" | ".vscode" | ".idea", true) => FileIconKind::FolderConfigOpen,
        ("assets" | "images" | "img" | "static" | "media", false) => FileIconKind::FolderAssets,
        ("assets" | "images" | "img" | "static" | "media", true) => FileIconKind::FolderAssetsOpen,
        ("components" | "ui", false) => FileIconKind::FolderComponents,
        ("components" | "ui", true) => FileIconKind::FolderComponentsOpen,
        ("build" | "dist" | "target" | "out", false) => FileIconKind::FolderBuild,
        ("build" | "dist" | "target" | "out", true) => FileIconKind::FolderBuildOpen,
        ("node_modules" | "vendor" | "deps", false) => FileIconKind::FolderDeps,
        ("node_modules" | "vendor" | "deps", true) => FileIconKind::FolderDepsOpen,
        (_, false) => FileIconKind::Folder,
        (_, true) => FileIconKind::FolderOpen,
    }
}

/// Matches exact well-known repository filenames before extension fallback.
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
        // Keep legacy Maven POM classification stable for existing Explorer callers.
        "pom.xml" => Some(FileIconKind::Html),
        _ => None,
    }
}

/// Matches dot-prefixed and Dockerfile-style repository filenames.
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
        || lower.starts_with("licence")
        || lower.starts_with("copying")
        || lower.starts_with("notice")
    {
        return Some(FileIconKind::License);
    }
    None
}
