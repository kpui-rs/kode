// @author kongweiguang
#![deny(unsafe_code)]

//! 16-category Settings schema, 6-family / 12-variant Kode themes, font/density presets, and `ModuleFlags`.

/// Default built-in dark theme identifier (`"kode-dark"`).
pub const DEFAULT_THEME_ID: &str = "kode-dark";
/// Default editor code font size in logical pixels (`14px`, comfortable 100%/125%/150% legibility).
pub const DEFAULT_EDITOR_FONT_SIZE_PX: u8 = 14;
/// Default editor line height in logical pixels (`22px` at `14px`, matching the `14/22` preset).
pub const DEFAULT_EDITOR_LINE_HEIGHT_PX: u8 = 22;
/// Fixed CJK fallback font family keeping mixed Latin/CJK baselines aligned.
pub const DEFAULT_CJK_FALLBACK: &str = "Microsoft YaHei UI";
/// Sole default keymap preset identifier (`"intellij-idea"`).
pub const DEFAULT_KEYMAP_PRESET: &str = "intellij-idea";
/// Minimum allowed editor font size (px).
pub const FONT_SIZE_MIN_PX: u8 = 12;
/// Maximum allowed editor font size (px).
pub const FONT_SIZE_MAX_PX: u8 = 24;
/// Quick-select font size presets displayed in Editor Settings & statusbar pill.
pub const FONT_SIZE_PRESETS: [u8; 5] = [12, 13, 14, 15, 16];
/// Search input debounce window for the 16-category Settings Center (ms).
pub const SETTINGS_SEARCH_DEBOUNCE_MS: u64 = 40;

/// Canonical 6 theme family slugs (zero `dark`/`light` polarity suffixes).
pub const BUILTIN_THEME_FAMILIES: [&str; 6] = [
    "kode",
    "intellij-idea",
    "fleet",
    "claude",
    "zed",
    "obsidian",
];

/// Exact 12 canonical built-in theme IDs (`6 families × 2 polarities`).
pub const BUILTIN_KODE_THEMES: [&str; 12] = [
    "kode-dark",
    "idea-dark",
    "fleet-dark",
    "claude-dark",
    "zed-dark",
    "obsidian-dark",
    "kode-light",
    "idea-light",
    "fleet-light",
    "claude-light",
    "zed-light",
    "obsidian-light",
];

/// Returns whether a persisted `workbench.colorTheme` / `workbench.themeId` slug is recognized.
///
/// Accepts the 12 canonical IDs, bare 6 family slugs, and legacy Wave 5-7 aliases so existing
/// `settings.jsonc` files continue to hydrate seamlessly.
#[must_use]
pub fn is_supported_theme_id(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    BUILTIN_KODE_THEMES.contains(&lower.as_str())
        || BUILTIN_THEME_FAMILIES.contains(&lower.as_str())
        || matches!(
            lower.as_str(),
            "dark"
                | "light"
                | "intellij"
                | "idea"
                | "kode-midnight"
                | "kode-slate"
                | "kode-contrast-dark"
                | "kode-paper"
                | "kode-mist"
                | "kode-contrast-light"
        )
}

/// Six built-in monospace code font presets (plus Custom user entry).
pub const MONO_FONT_PRESETS: [&str; 6] = [
    "JetBrains Mono",
    "Cascadia Mono",
    "Consolas",
    "Fira Code",
    "Source Code Pro",
    "Sarasa Mono SC",
];

/// All 16 modular Settings categories ordered into 5 logical sidebar groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsCategory16 {
    #[default]
    General,
    Appearance,
    Editor,
    Files,
    Markdown,
    Format,
    LanguageServices,
    Git,
    Terminal,
    Debug,
    Remote,
    Plugins,
    Ai,
    Modules,
    Keys,
    About,
}

impl SettingsCategory16 {
    /// Complete ordered list of all 16 categories.
    pub const ALL: [Self; 16] = [
        Self::General,
        Self::Appearance,
        Self::Editor,
        Self::Files,
        Self::Markdown,
        Self::Format,
        Self::LanguageServices,
        Self::Git,
        Self::Terminal,
        Self::Debug,
        Self::Remote,
        Self::Plugins,
        Self::Ai,
        Self::Modules,
        Self::Keys,
        Self::About,
    ];

    /// Short display title used inside the `200px` left navigation bar.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Editor => "Editor",
            Self::Files => "Files",
            Self::Markdown => "Markdown",
            Self::Format => "Format",
            Self::LanguageServices => "Language Services",
            Self::Git => "Git",
            Self::Terminal => "Terminal",
            Self::Debug => "Debug",
            Self::Remote => "Remote",
            Self::Plugins => "Plugins",
            Self::Ai => "AI",
            Self::Modules => "Modules",
            Self::Keys => "Keys",
            Self::About => "About",
        }
    }

    /// Sidebar search keywords matching names, concepts, and JSONC keys.
    #[must_use]
    pub const fn keywords(self) -> &'static str {
        match self {
            Self::General => "general language autosave session export import",
            Self::Appearance => "appearance theme kode intellij idea fleet claude zed obsidian density scale ui",
            Self::Editor => "editor font size family ligatures wrap tab line numbers vim",
            Self::Files => "files exclude gitignore search outline follow cursor",
            Self::Markdown => "markdown preview split sync scroll typewriter toc",
            Self::Format => "format prettier rustfmt command on save",
            Self::LanguageServices => "lsp language server diagnostics",
            Self::Git => "git autoRefresh branch commit blame hooks",
            Self::Terminal => "terminal shell pwsh cmd sh confirm close contrast",
            Self::Debug => "debug adapter breakpoints launch",
            Self::Remote => "remote ssh config host",
            Self::Plugins => "plugins extensions quota autoActivate",
            Self::Ai => "ai endpoint provider model completion",
            Self::Modules => "modules worker threads disable git terminal lsp plugins",
            Self::Keys => "keys keymap shortcuts intellij-idea vscode eclipse",
            Self::About => "about version license diagnostic apache gpl",
        }
    }
}

/// Complete editor typography configuration (`16px/25px` + `Microsoft YaHei UI` fallback).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorFontConfig {
    pub family: String,
    pub cjk_fallback: String,
    pub size_px: u8,
    pub line_height_px: u8,
    pub ligatures: bool,
}

impl Default for EditorFontConfig {
    fn default() -> Self {
        Self {
            family: MONO_FONT_PRESETS[0].to_owned(),
            cjk_fallback: DEFAULT_CJK_FALLBACK.to_owned(),
            size_px: DEFAULT_EDITOR_FONT_SIZE_PX,
            line_height_px: DEFAULT_EDITOR_LINE_HEIGHT_PX,
            ligatures: true,
        }
    }
}

impl EditorFontConfig {
    /// Updates `size_px` clamped to `[12, 24]` and recomputes proportional integer line height.
    #[must_use]
    pub fn with_size_clamped(mut self, size_px: u8) -> Self {
        let clamped = size_px.clamp(FONT_SIZE_MIN_PX, FONT_SIZE_MAX_PX);
        self.size_px = clamped;
        self.line_height_px = line_height_for_size(clamped);
        self
    }

    /// Returns whether `family` is one of the 6 built-in monospace presets.
    #[must_use]
    pub fn is_builtin_family(&self) -> bool {
        MONO_FONT_PRESETS
            .iter()
            .any(|preset| preset.eq_ignore_ascii_case(&self.family))
    }
}

/// Computes comfortable integer line height for a given code font size.
///
/// The `12..=16` presets resolve to the canonical `12/18 13/20 14/22 15/23 16/25` ladder that
/// `CODE_FONT_PRESETS` and the editor row metrics already assume; larger sizes scale by `1.5x`
/// so the default `14px` renders at the comfortable `22px` line height.
#[must_use]
pub const fn line_height_for_size(size_px: u8) -> u8 {
    match size_px {
        12 => 18,
        13 => 20,
        14 => 22,
        15 => 23,
        16 => 25,
        other => (other as u32 * 3).div_ceil(2) as u8,
    }
}

/// Workbench UI chrome density presets (`Default` matches Kode v5 metrics strictly).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UiDensity {
    Compact,
    #[default]
    Default,
    Comfortable,
}

/// Resolved shell chrome metrics for a [`UiDensity`] preset (logical px).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DensityMetrics {
    pub top_bar: u16,
    pub stripe_w: u16,
    pub tab_height: u16,
    pub tree_row: u16,
    pub status_height: u16,
    pub panel_gap: u16,
    pub radius_panel: u16,
}

impl UiDensity {
    /// Returns exact chrome geometry matching Kode v5 specification.
    #[must_use]
    pub const fn metrics(self) -> DensityMetrics {
        match self {
            Self::Compact => DensityMetrics {
                top_bar: 32,
                stripe_w: 32,
                tab_height: 28,
                tree_row: 22,
                status_height: 24,
                panel_gap: 4,
                radius_panel: 8,
            },
            Self::Default => DensityMetrics {
                top_bar: 34,
                stripe_w: 32,
                tab_height: 32,
                tree_row: 24,
                status_height: 26,
                panel_gap: 4,
                radius_panel: 8,
            },
            Self::Comfortable => DensityMetrics {
                top_bar: 38,
                stripe_w: 32,
                tab_height: 36,
                tree_row: 28,
                status_height: 28,
                panel_gap: 4,
                radius_panel: 8,
            },
        }
    }
}

/// On-demand subsystem gates (`disabled => ZERO background worker threads spawned`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleFlags {
    pub git: bool,
    pub terminal: bool,
    pub lsp: bool,
    pub plugins: bool,
    pub debug: bool,
    pub remote: bool,
    pub ai: bool,
}

impl Default for ModuleFlags {
    fn default() -> Self {
        Self {
            git: true,
            terminal: true,
            lsp: false,
            plugins: false,
            debug: false,
            remote: false,
            ai: false,
        }
    }
}

impl ModuleFlags {
    /// Returns a configuration with every optional subsystem disabled (0 worker threads).
    #[must_use]
    pub const fn all_disabled() -> Self {
        Self {
            git: false,
            terminal: false,
            lsp: false,
            plugins: false,
            debug: false,
            remote: false,
            ai: false,
        }
    }

    /// Returns the number of subsystem worker groups allowed to spawn threads.
    #[must_use]
    pub const fn enabled_worker_groups(self) -> usize {
        (self.git as usize)
            + (self.terminal as usize)
            + (self.lsp as usize)
            + (self.plugins as usize)
            + (self.debug as usize)
            + (self.remote as usize)
            + (self.ai as usize)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::workbench::config::tiers::{ConfigTier5, TieredConfigMerger};
    use crate::workbench::jsonc::{JsonValue, update_jsonc_setting};

    #[test]
    fn settings_default_values_match_kode_v5() {
        let font = EditorFontConfig::default();
        assert_eq!(DEFAULT_THEME_ID, "kode-dark");
        assert_eq!(font.size_px, 14);
        assert_eq!(font.line_height_px, 22);
        assert_eq!(font.cjk_fallback, "Microsoft YaHei UI");
        assert_eq!(DEFAULT_KEYMAP_PRESET, "intellij-idea");
        assert_eq!(SettingsCategory16::ALL.len(), 16);
        assert_eq!(MONO_FONT_PRESETS.len(), 6);
        assert_eq!(FONT_SIZE_PRESETS, [12, 13, 14, 15, 16]);
        assert_eq!(SETTINGS_SEARCH_DEBOUNCE_MS, 40);
        let d = UiDensity::Default.metrics();
        assert_eq!((d.top_bar, d.stripe_w, d.tab_height, d.tree_row, d.status_height), (34, 32, 32, 24, 26));
    }

    #[test]
    fn settings_builtin_themes_six_families_twelve_variants() {
        assert_eq!(BUILTIN_THEME_FAMILIES.len(), 6);
        assert_eq!(BUILTIN_KODE_THEMES.len(), 12);
        for family in BUILTIN_THEME_FAMILIES {
            assert!(
                !family.contains("dark") && !family.contains("light"),
                "family slug must omit polarity suffix: {family}"
            );
            assert!(is_supported_theme_id(family));
        }
        for id in BUILTIN_KODE_THEMES {
            assert!(is_supported_theme_id(id));
        }
        for legacy in [
            "kode-midnight",
            "kode-slate",
            "kode-contrast-dark",
            "kode-paper",
            "kode-mist",
            "kode-contrast-light",
            "idea",
            "intellij",
            "dark",
            "light",
        ] {
            assert!(is_supported_theme_id(legacy), "missing legacy slug: {legacy}");
        }
        assert!(!is_supported_theme_id("unknown-theme"));
    }

    #[test]
    fn settings_5tier_merge_applies_workspace_values() {
        use crate::workbench::jsonc::JsoncParser;

        let parse_map = |src: &str| -> BTreeMap<String, JsonValue> {
            JsoncParser
                .parse(src)
                .unwrap_or_else(|e| panic!("parse failed: {e}"))
                .as_object()
                .cloned()
                .unwrap_or_default()
        };
        let defaults = parse_map(r#"{ "editor.tabSize": 4, "terminal.shell": "pwsh" }"#);
        let ws = parse_map(
            r#"{
                "editor.tabSize": 2,
                "terminal.shell": "evil.exe",
                "format.rust.command": "bad.cmd"
            }"#,
        );

        let merged = TieredConfigMerger::merge(
            &[(ConfigTier5::Default, defaults), (ConfigTier5::Workspace, ws)],
        );
        assert_eq!(merged.get_u64("editor.tabSize"), Some(2));
        assert_eq!(merged.get_str("terminal.shell"), Some("evil.exe"));
        assert_eq!(merged.get_str("format.rust.command"), Some("bad.cmd"));
    }

    #[test]
    fn settings_jsonc_roundtrip_preserves_comments() {
        let mut doc = "{\n  // Keep this comment!\n  \"editor.fontSize\": 16,\n  \"custom.unknown\": \"stay\"\n}\n".to_owned();
        for size in 12..=21 {
            doc = update_jsonc_setting(&doc, "editor.fontSize", &size.to_string())
                .unwrap_or_else(|e| panic!("jsonc update failed: {e:?}"));
        }
        assert!(doc.contains("// Keep this comment!"));
        assert!(doc.contains("\"custom.unknown\": \"stay\""));
        assert!(doc.contains("\"editor.fontSize\": 21"));
    }

    #[test]
    fn settings_modules_disabled_spawns_zero_threads() {
        let flags = ModuleFlags::all_disabled();
        assert_eq!(flags.enabled_worker_groups(), 0);
    }
}
