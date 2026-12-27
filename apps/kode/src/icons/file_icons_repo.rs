// @author kongweiguang
#![deny(unsafe_code)]

//! Repository, config, media, generic layered file icons plus Explorer classification logic.

use kpui::render::{IconLayer, LayeredIconDescriptor};

use super::builder::{descriptor, fcircle, frect, poly, scircle, seg, sheet_base, srect};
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
        FileIconKind::Git => {
            let mut l = sheet_base(palette);
            l.push(poly(
                &[[8.0, 5.0], [12.0, 9.0], [8.0, 13.0], [4.0, 9.0]],
                palette.git,
            ));
            l.push(fcircle(6.8, 7.4, 0.75, palette.glyph_light));
            l.push(fcircle(6.8, 10.8, 0.75, palette.glyph_light));
            l.push(fcircle(9.4, 8.4, 0.75, palette.glyph_light));
            l.push(seg(6.8, 7.4, 6.8, 10.8, 0.9, palette.glyph_light));
            l.push(seg(6.8, 9.4, 8.4, 8.6, 0.9, palette.glyph_light));
            l.push(seg(8.4, 8.6, 9.4, 8.4, 0.9, palette.glyph_light));
            l
        }
        FileIconKind::Cargo => {
            let mut l = sheet_base(palette);
            l.push(frect(4.0, 6.6, 8.0, 6.6, 1.1, palette.rust_hi));
            l.push(frect(3.8, 6.2, 8.4, 1.8, 0.85, palette.rust));
            l.push(seg(8.0, 6.4, 8.0, 13.0, 0.95, palette.rust));
            l.push(seg(4.2, 9.2, 11.8, 9.2, 0.95, palette.rust));
            l
        }
        FileIconKind::Lock => {
            let mut l = sheet_base(palette);
            l.push(frect(4.6, 8.0, 6.8, 4.6, 1.2, palette.lock));
            l.push(srect(5.6, 4.6, 4.8, 5.6, 2.2, 1.15, palette.lock));
            l.push(fcircle(8.0, 10.0, 0.85, palette.glyph_dark));
            l.push(seg(8.0, 10.2, 8.0, 11.4, 0.95, palette.glyph_dark));
            l
        }
        FileIconKind::License => {
            let mut l = sheet_base(palette);
            l.push(poly(
                &[
                    [8.0, 4.0],
                    [12.0, 5.6],
                    [11.2, 10.2],
                    [8.0, 12.6],
                    [4.8, 10.2],
                    [4.0, 5.6],
                ],
                palette.license,
            ));
            l.push(seg(6.1, 8.2, 7.3, 9.5, 1.05, palette.glyph_light));
            l.push(seg(7.3, 9.5, 10.0, 6.6, 1.05, palette.glyph_light));
            l
        }
        FileIconKind::Env => {
            let mut l = sheet_base(palette);
            l.push(fcircle(6.6, 9.2, 1.6, palette.env));
            l.push(fcircle(6.6, 9.2, 0.65, palette.sheet));
            l.push(seg(8.0, 9.2, 11.8, 9.2, 1.4, palette.env));
            l.push(seg(10.4, 9.2, 10.4, 10.8, 1.2, palette.env));
            l.push(seg(11.2, 9.2, 11.2, 10.4, 1.2, palette.env));
            l
        }
        FileIconKind::Docker => {
            let mut l = sheet_base(palette);
            l.push(frect(3.8, 8.4, 8.4, 4.0, 1.8, palette.docker));
            l.push(frect(5.2, 6.4, 2.0, 1.8, 0.3, palette.tsx));
            l.push(frect(7.4, 6.4, 2.0, 1.8, 0.3, palette.tsx));
            l.push(frect(7.4, 4.6, 2.0, 1.8, 0.3, palette.docker));
            l.push(fcircle(10.2, 9.8, 0.5, palette.glyph_light));
            l
        }
        _ => return None,
    };
    Some(layers)
}

/// Config, image, archive, binary, and generic document emblems.
fn misc_repo_layers(palette: &IconPalette, kind: FileIconKind) -> Option<Vec<IconLayer>> {
    let layers = match kind {
        FileIconKind::Config => {
            let mut l = sheet_base(palette);
            l.push(seg(4.2, 6.6, 11.8, 6.6, 1.1, palette.config));
            l.push(seg(4.2, 9.4, 11.8, 9.4, 1.1, palette.config));
            l.push(seg(4.2, 12.2, 11.8, 12.2, 1.1, palette.config));
            l.push(fcircle(6.2, 6.6, 1.0, palette.glyph_light));
            l.push(fcircle(9.6, 9.4, 1.0, palette.glyph_light));
            l.push(fcircle(7.4, 12.2, 1.0, palette.glyph_light));
            l
        }
        FileIconKind::Image => {
            let mut l = sheet_base(palette);
            l.push(frect(3.4, 5.0, 9.2, 7.8, 1.2, palette.image));
            l.push(frect(4.2, 5.8, 7.6, 5.4, 0.8, palette.docs));
            l.push(fcircle(9.8, 7.6, 0.85, palette.archive));
            l.push(poly(
                &[[4.4, 11.2], [6.8, 8.4], [8.8, 11.2]],
                palette.license,
            ));
            l.push(poly(
                &[[7.4, 11.2], [9.4, 9.2], [11.6, 11.2]],
                palette.components,
            ));
            l
        }
        FileIconKind::Archive => {
            let mut l = sheet_base(palette);
            l.push(frect(4.0, 6.6, 8.0, 6.2, 1.1, palette.archive));
            l.push(frect(3.6, 5.8, 8.8, 1.8, 0.8, palette.javascript));
            l.push(seg(8.0, 7.8, 8.0, 11.8, 0.95, palette.glyph_dark));
            l.push(seg(7.3, 9.0, 8.7, 9.0, 0.8, palette.glyph_dark));
            l.push(seg(7.3, 10.8, 8.7, 10.8, 0.8, palette.glyph_dark));
            l
        }
        FileIconKind::Binary => {
            let mut l = sheet_base(palette);
            l.push(frect(4.0, 5.4, 8.0, 7.8, 1.6, palette.binary));
            l.push(scircle(6.2, 9.2, 1.35, 1.0, palette.glyph_light));
            l.push(seg(9.8, 7.9, 9.8, 10.6, 1.15, palette.glyph_light));
            l.push(seg(8.9, 8.2, 9.8, 7.7, 0.95, palette.glyph_light));
            l
        }
        FileIconKind::GenericFile => {
            let mut l = sheet_base(palette);
            l.push(seg(4.6, 7.0, 11.4, 7.0, 1.0, palette.generic));
            l.push(seg(4.6, 9.4, 10.0, 9.4, 1.0, palette.generic));
            l.push(seg(4.6, 11.8, 8.6, 11.8, 1.0, palette.generic));
            l
        }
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
