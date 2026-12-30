// @author kongweiguang
#![deny(unsafe_code)]

//! Externalized JSONC theme catalog with embedded built-ins and confined `include` loading.
//!
//! Security boundary: `include` chains enforce directory confinement (rejecting `..`, absolute,
//! drive-prefix, and symlink escapes), cycle detection, max depth (`16`), and a shared `1 MiB`
//! byte budget so untrusted user theme packs cannot hang or exfiltrate host files.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use kode_core::workbench::JsoncParser;

use super::kode_theme_json::{
    ThemeJsonError, apply_theme_value_layer, parse_custom_theme_jsonc,
};
use super::kode_themes::{KodePalette, KodeThemeId};

/// Maximum nested `include` depth allowed inside a custom theme JSONC file.
pub(crate) const MAX_INCLUDE_DEPTH: usize = 16;
/// Shared maximum total bytes read across a single theme and all its `include` ancestors.
pub(crate) const MAX_THEME_BYTES: u64 = 1024 * 1024;

/// Embedded external JSONC source for one built-in Kode theme variant.
pub(crate) const fn builtin_theme_jsonc(id: KodeThemeId) -> &'static str {
    match id {
        KodeThemeId::KodeDark => include_str!("../../assets/themes/kode-dark.jsonc"),
        KodeThemeId::IdeaDark => include_str!("../../assets/themes/idea-dark.jsonc"),
        KodeThemeId::FleetDark => include_str!("../../assets/themes/fleet-dark.jsonc"),
        KodeThemeId::ClaudeDark => include_str!("../../assets/themes/claude-dark.jsonc"),
        KodeThemeId::ZedDark => include_str!("../../assets/themes/zed-dark.jsonc"),
        KodeThemeId::ObsidianDark => include_str!("../../assets/themes/obsidian-dark.jsonc"),
        KodeThemeId::KodeLight => include_str!("../../assets/themes/kode-light.jsonc"),
        KodeThemeId::IdeaLight => include_str!("../../assets/themes/idea-light.jsonc"),
        KodeThemeId::FleetLight => include_str!("../../assets/themes/fleet-light.jsonc"),
        KodeThemeId::ClaudeLight => include_str!("../../assets/themes/claude-light.jsonc"),
        KodeThemeId::ZedLight => include_str!("../../assets/themes/zed-light.jsonc"),
        KodeThemeId::ObsidianLight => include_str!("../../assets/themes/obsidian-light.jsonc"),
    }
}

/// Loads one built-in theme directly from its embedded `assets/themes/*.jsonc` source.
pub(crate) fn load_builtin_theme_from_jsonc(id: KodeThemeId) -> Result<KodePalette, ThemeJsonError> {
    let fallback = KodePalette::build(id.tokens());
    parse_custom_theme_jsonc(builtin_theme_jsonc(id), &fallback)
        .map(|parsed| preserve_builtin_stripe_tokens(id, parsed.palette))
}

/// Reapplies preset-owned chrome and neutral list tokens that JSONC themes do not encode.
fn preserve_builtin_stripe_tokens(id: KodeThemeId, mut palette: KodePalette) -> KodePalette {
    let tokens = id.tokens();
    palette.raw.stripe_active_bg = tokens.stripe_active_bg;
    palette.raw.stripe_active_hover = tokens.stripe_active_hover;
    palette.raw.list_selected_focused = tokens.list_selected_focused;
    palette.raw.list_selected_unfocused = tokens.list_selected_unfocused;
    palette.raw.list_hover = tokens.list_hover;
    KodePalette::build(palette.raw)
}

/// Borrowed descriptor for a plugin-contributed JSON/JSONC theme file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PluginThemeSource<'a> {
    pub(crate) plugin_id: &'a str,
    pub(crate) theme_id: &'a str,
    pub(crate) label: &'a str,
    pub(crate) plugin_root: &'a Path,
    pub(crate) theme_path: &'a Path,
}

/// Prefix used to keep plugin-contributed theme keys isolated from built-in presets.
pub(crate) const PLUGIN_THEME_KEY_PREFIX: &str = "plugin:";

/// Returns the collision-free catalog identifier for a plugin-contributed theme.
pub(crate) fn plugin_theme_catalog_id(plugin_id: &str, theme_id: &str) -> String {
    format!(
        "{PLUGIN_THEME_KEY_PREFIX}{}:{}",
        plugin_id.trim().to_ascii_lowercase(),
        theme_id.trim().to_ascii_lowercase()
    )
}

/// One loaded theme entry from the catalog (built-in or user override directory).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CatalogThemeEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) is_user: bool,
    pub(crate) palette: KodePalette,
    pub(crate) warnings: Vec<String>,
}

/// Snapshot of all built-in + user override themes plus any non-fatal load diagnostics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ThemeCatalogSnapshot {
    pub(crate) entries: BTreeMap<String, CatalogThemeEntry>,
    pub(crate) problems: Vec<String>,
}

impl ThemeCatalogSnapshot {
    /// Loads all 8 embedded JSONC built-ins and overlays valid user `.json`/`.jsonc` files.
    pub(crate) fn load(user_dir: Option<&Path>) -> Self {
        Self::load_with_assets(None, user_dir)
    }

    /// Loads externalized themes from `asset_dir` when present, gracefully falling back to
    /// embedded JSONC (and then compiled presets) so missing or corrupt assets never block startup.
    pub(crate) fn load_with_assets(asset_dir: Option<&Path>, user_dir: Option<&Path>) -> Self {
        Self::load_with_assets_and_safe_mode(
            asset_dir,
            user_dir,
            crate::ops_recovery::is_safe_mode(),
        )
    }

    /// Loads built-in and optional user themes using an explicit `safe_mode` flag.
    pub(crate) fn load_with_assets_and_safe_mode(
        asset_dir: Option<&Path>,
        user_dir: Option<&Path>,
        safe_mode: bool,
    ) -> Self {
        let mut snapshot = Self::default();
        for id in KodeThemeId::ALL {
            let disk_palette = asset_dir
                .filter(|dir| dir.is_dir())
                .and_then(|dir| load_disk_builtin_asset(dir, id, &mut snapshot.problems));
            let palette = match disk_palette {
                Some(loaded) => loaded,
                None => match load_builtin_theme_from_jsonc(id) {
                    Ok(loaded) => loaded,
                    Err(err) => {
                        snapshot.problems.push(format!(
                            "built-in theme '{}' failed JSONC parse ({err}); using compiled fallback", // I18N-ALLOW: internal theme JSONC parse diagnostic
                            id.id()
                        ));
                        id.build_palette()
                    }
                },
            };
            snapshot.entries.insert(
                id.id().to_owned(),
                CatalogThemeEntry {
                    id: id.id().to_owned(),
                    name: id.variant_name().to_owned(),
                    is_user: false,
                    palette,
                    warnings: Vec::new(),
                },
            );
        }
        if !safe_mode
            && let Some(dir) = user_dir
            && dir.is_dir()
        {
            load_user_themes_dir(dir, &mut snapshot);
        }
        snapshot
    }

    /// Loads one plugin-contributed `.json`/`.jsonc` theme under strict `plugin_root` confinement.
    ///
    /// Rejects non-JSON/JSONC extensions, symlink or `..` escapes, include cycles, nesting beyond
    /// `MAX_INCLUDE_DEPTH`, and files exceeding the shared `MAX_THEME_BYTES` (`1 MiB`) budget.
    pub(crate) fn apply_plugin_theme(
        &mut self,
        source: PluginThemeSource<'_>,
    ) -> Result<String, ThemeJsonError> {
        if !is_theme_extension(source.theme_path) {
            let err = ThemeJsonError::new(format!(
                "plugin theme '{}' must use .json or .jsonc extension",
                source.theme_path.display()
            ));
            self.problems.push(format!(
                "plugin theme '{}:{}' rejected: {err}",
                source.plugin_id, source.theme_id
            ));
            return Err(err);
        }
        let fallback = KodePalette::build(KodeThemeId::KodeDark.tokens());
        match load_plugin_theme_file_with_includes(source.theme_path, source.plugin_root, &fallback) {
            Ok(parsed) => {
                let id = plugin_theme_catalog_id(source.plugin_id, source.theme_id);
                let name = if source.label.trim().is_empty() {
                    parsed
                        .name
                        .unwrap_or_else(|| source.theme_id.trim().to_owned())
                } else {
                    source.label.trim().to_owned()
                };
                self.entries.insert(
                    id.clone(),
                    CatalogThemeEntry {
                        id: id.clone(),
                        name,
                        is_user: true,
                        palette: parsed.palette,
                        warnings: parsed.warnings,
                    },
                );
                Ok(id)
            }
            Err(err) => {
                self.problems.push(format!(
                    "plugin theme '{}:{}' rejected: {err}",
                    source.plugin_id, source.theme_id
                ));
                Err(err)
            }
        }
    }

    /// Overlays a slice of plugin-contributed themes, collecting any rejections into `problems`.
    #[cfg(test)]
    pub(crate) fn overlay_plugin_themes(&mut self, themes: &[PluginThemeSource<'_>]) {
        for theme in themes {
            let _ = self.apply_plugin_theme(*theme);
        }
    }

    /// Removes all plugin-contributed themes while preserving built-in and user directory themes.
    #[cfg(test)]
    pub(crate) fn remove_plugin_themes(&mut self) {
        self.entries
            .retain(|key, _| !key.starts_with(PLUGIN_THEME_KEY_PREFIX));
    }

    /// Iterates over active plugin-contributed theme entries in deterministic sorted order.
    pub(crate) fn plugin_entries(&self) -> impl Iterator<Item = &CatalogThemeEntry> {
        self.entries
            .iter()
            .filter(|(key, _)| key.starts_with(PLUGIN_THEME_KEY_PREFIX))
            .map(|(_, entry)| entry)
    }
}

/// Attempts to read `<asset_dir>/<id>.jsonc` within `asset_dir` confinement, recording warnings on error.
fn load_disk_builtin_asset(
    asset_dir: &Path,
    id: KodeThemeId,
    problems: &mut Vec<String>,
) -> Option<KodePalette> {
    let path = asset_dir.join(format!("{}.jsonc", id.id()));
    if !path.is_file() {
        return None;
    }
    let fallback = id.build_palette();
    match load_theme_file_with_includes(&path, asset_dir, &fallback) {
        Ok(parsed) => {
            for warning in parsed.warnings {
                problems.push(format!("asset theme '{}': {warning}", id.id()));
            }
            Some(preserve_builtin_stripe_tokens(id, parsed.palette))
        }
        Err(err) => {
            problems.push(format!(
                "asset theme '{}' invalid ({err}); using embedded fallback",
                id.id()
            ));
            None
        }
    }
}

/// Resolves the platform user themes override directory without mutating the workspace repo.
#[allow(dead_code, reason = "Used by runtime ThemeWatcher integration")]
pub(crate) fn user_themes_dir() -> Option<PathBuf> {
    kode_core::workbench::resolve_user_data_dir().map(|dir| dir.join("themes"))
}

fn load_user_themes_dir(dir: &Path, snapshot: &mut ThemeCatalogSnapshot) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        snapshot
            .problems
            .push(format!("cannot read themes dir '{}'", dir.display()));
        return;
    };
    let mut paths: Vec<PathBuf> = read_dir
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_theme_extension(path))
        .collect();
    paths.sort();

    let fallback = KodePalette::build(KodeThemeId::KodeDark.tokens());
    for path in paths {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let id = stem.to_ascii_lowercase();
        match load_theme_file_with_includes(&path, dir, &fallback) {
            Ok(parsed) => {
                snapshot.entries.insert(
                    id.clone(),
                    CatalogThemeEntry {
                        id,
                        name: parsed.name.unwrap_or_else(|| stem.to_owned()),
                        is_user: true,
                        palette: parsed.palette,
                        warnings: parsed.warnings,
                    },
                );
            }
            Err(err) => {
                snapshot
                    .problems
                    .push(format!("theme '{}' ignored: {err}", path.display()));
            }
        }
    }
}

/// Checks whether a filename carries `.json` or `.jsonc`.
pub(crate) fn is_theme_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json") || ext.eq_ignore_ascii_case("jsonc"))
}

/// Loads one theme file and resolves nested `include` chains strictly inside `allowed_root`.
pub(crate) fn load_theme_file_with_includes(
    path: &Path,
    allowed_root: &Path,
    fallback: &KodePalette,
) -> Result<super::kode_theme_json::ParsedTheme, ThemeJsonError> {
    load_theme_file_impl(path, allowed_root, fallback, false)
}

/// Loads a plugin theme with graceful token recovery and polarity-matched default base.
fn load_plugin_theme_file_with_includes(
    path: &Path,
    allowed_root: &Path,
    fallback: &KodePalette,
) -> Result<super::kode_theme_json::ParsedTheme, ThemeJsonError> {
    load_theme_file_impl(path, allowed_root, fallback, true)
}

fn load_theme_file_impl(
    path: &Path,
    allowed_root: &Path,
    fallback: &KodePalette,
    graceful: bool,
) -> Result<super::kode_theme_json::ParsedTheme, ThemeJsonError> {
    let canon_root = fs::canonicalize(allowed_root)
        .map_err(|err| ThemeJsonError::new(format!("theme root unavailable: {err}")))?;
    let mut ctx = IncludeCtx {
        canon_root,
        visited: BTreeSet::new(),
        bytes_read: 0,
        tokens: fallback.raw,
        surfaces: super::kode_themes::SemanticSurfaceOverrides::default(),
        name: None,
        warnings: Vec::new(),
        graceful,
    };
    ctx.load_recursive(path, 0)?;
    Ok(super::kode_theme_json::ParsedTheme {
        name: ctx.name,
        palette: KodePalette::build(ctx.tokens).with_surfaces(ctx.surfaces),
        warnings: ctx.warnings,
    })
}

struct IncludeCtx {
    canon_root: PathBuf,
    visited: BTreeSet<PathBuf>,
    bytes_read: u64,
    tokens: super::kode_themes::KodeThemeTokens,
    surfaces: super::kode_themes::SemanticSurfaceOverrides,
    name: Option<String>,
    warnings: Vec<String>,
    graceful: bool,
}

impl IncludeCtx {
    fn load_recursive(&mut self, path: &Path, depth: usize) -> Result<(), ThemeJsonError> {
        if depth > MAX_INCLUDE_DEPTH {
            return Err(ThemeJsonError::new(format!(
                "theme include depth exceeded limit ({MAX_INCLUDE_DEPTH})"
            )));
        }
        let canon = fs::canonicalize(path)
            .map_err(|err| ThemeJsonError::new(format!("cannot open '{}': {err}", path.display())))?;
        if !canon.starts_with(&self.canon_root) {
            return Err(ThemeJsonError::new(format!(
                "theme include '{}' escapes allowed directory",
                path.display()
            )));
        }
        if !self.visited.insert(canon.clone()) {
            return Err(ThemeJsonError::new(format!(
                "cyclic theme include detected at '{}'",
                canon.display()
            )));
        }
        let meta = fs::metadata(&canon)
            .map_err(|err| ThemeJsonError::new(format!("cannot stat theme file: {err}")))?;
        let next_bytes = self.bytes_read.saturating_add(meta.len());
        if next_bytes > MAX_THEME_BYTES {
            return Err(ThemeJsonError::new(format!(
                "theme include byte budget exceeded ({MAX_THEME_BYTES} B)"
            )));
        }
        self.bytes_read = next_bytes;
        let source = fs::read_to_string(&canon)
            .map_err(|err| ThemeJsonError::new(format!("cannot read theme file: {err}")))?;
        let root = JsoncParser
            .parse(kode_core::decode_text_input(&source).trim())
            .map_err(|err| ThemeJsonError::new(format!("theme JSONC parse failed: {err}")))?; // I18N-ALLOW: internal theme JSONC parse diagnostic

        if let Some(include_rel) = root.get("include").and_then(|v| v.as_str()) {
            validate_relative_include(include_rel)?;
            let parent = canon.parent().unwrap_or(&self.canon_root);
            let child_path = parent.join(include_rel);
            self.load_recursive(&child_path, depth + 1)?;
        }
        apply_theme_value_layer(
            &root,
            &mut self.tokens,
            &mut self.surfaces,
            &mut self.name,
            &mut self.warnings,
            self.graceful,
        )?;
        self.visited.remove(&canon);
        Ok(())
    }
}

fn validate_relative_include(raw: &str) -> Result<(), ThemeJsonError> {
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        return Err(ThemeJsonError::new(format!(
            "theme include '{raw}' must be a relative path"
        )));
    }
    for comp in candidate.components() {
        if matches!(
            comp,
            Component::Prefix(_) | Component::RootDir | Component::ParentDir
        ) {
            return Err(ThemeJsonError::new(format!(
                "theme include '{raw}' escapes allowed directory"
            )));
        }
    }
    Ok(())
}
