// @author kongweiguang
#![deny(unsafe_code)]

//! Wave G / v5 extended Settings state (pure-Kode 8 themes, font config, density, modules).

use kode_core::workbench::{
    DEFAULT_THEME_ID, DiskConflictStatus, EditorFontConfig, FONT_SIZE_MAX_PX, FONT_SIZE_MIN_PX,
    JsonValue, ModuleFlags, SettingsCategory16, UiDensity, is_supported_theme_id,
};

/// Discrete UI zoom percentages offered in Settings -> Appearance.
pub(crate) const UI_ZOOM_PRESETS: [u8; 8] = [75, 90, 100, 110, 125, 150, 175, 200];
/// Discrete UI font sizes (px) offered in Settings -> Appearance.
pub(crate) const UI_FONT_SIZE_PRESETS: [u8; 5] = [12, 13, 14, 15, 16];
/// Default workbench UI font size (px), matching `FontScale::default().base()`.
pub(crate) const DEFAULT_UI_FONT_SIZE_PX: u8 = 13;

/// Hydrates persisted Explorer sort mode and folders-first grouping from JSONC.
pub(super) fn hydrate_explorer_view_settings(settings: &mut super::SettingsState, root: &JsonValue) {
    use crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode;
    if let Some(raw) = root.get("explorer.sortBy").and_then(JsonValue::as_str)
        && let Some(mode) = ExplorerSortMode::from_setting(raw)
    {
        settings.explorer_sort_by = mode;
    }
    if let Some(v) = root.get("explorer.foldersFirst").and_then(JsonValue::as_bool) {
        settings.explorer_folders_first = v;
    }
}

/// Isolated state for the Settings -> Keymap inline shortcut filter input.
///
/// Kept separate from the sidebar `search_query`/`search_focused` fields so clicking the Keymap
/// filter box never highlights or mutates the sidebar search input or hides sidebar categories.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeymapFilterState {
    pub(crate) query: String,
    pub(crate) focused: bool,
    pub(crate) select_all: bool,
}

impl KeymapFilterState {
    /// Drops focus and selection while preserving any typed filter text.
    pub(crate) fn blur(&mut self) {
        self.focused = false;
        self.select_all = false;
    }

    /// Clears query text, selection, and focus (used on Settings open/cancel).
    pub(crate) fn reset(&mut self) {
        self.query.clear();
        self.focused = false;
        self.select_all = false;
    }

    /// Clears the filter text and select-all flag while keeping focus inside the input.
    pub(crate) fn clear_keeping_focus(&mut self) {
        self.query.clear();
        self.select_all = false;
        self.focused = true;
    }
}

impl super::SettingsState {
    /// Computes a lightweight hash of both Settings text inputs so typing, focus changes,
    /// selection toggles, and clears immediately invalidate `REGION_OVERLAY`.
    pub(crate) fn search_impact_hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for byte in self.search_query.as_bytes() {
            h ^= u64::from(*byte);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h ^= u64::from(self.search_focused)
            | (u64::from(self.search_select_all) << 1)
            | (u64::from(self.font_size_editing) << 2)
            | (u64::from(self.keymap_filter.focused) << 3)
            | (u64::from(self.keymap_filter.select_all) << 4);
        h = h.rotate_left(17) ^ 0x9e37_79b9_7f4a_7c15_u64;
        for byte in self.keymap_filter.query.as_bytes() {
            h ^= u64::from(*byte);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
}

/// Extended 16-category Settings Center state attached to [`super::SettingsState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SettingsV5State {
    pub(crate) selected_theme_id: String,
    pub(crate) icon_theme: String,
    pub(crate) window_backdrop: String,
    pub(crate) follow_system_theme: bool,
    pub(crate) render_backend: String,
    pub(crate) cli_render_backend: bool,
    pub(crate) font_config: EditorFontConfig,
    pub(crate) italic_comments: bool,
    pub(crate) render_whitespace: String,
    pub(crate) cursor_style: String,
    pub(crate) ui_density: UiDensity,
    pub(crate) ui_scale_pct: u8,
    pub(crate) ui_font_size: u8,
    pub(crate) modules: ModuleFlags,
    pub(crate) active_category: SettingsCategory16,
    pub(crate) disk_conflict: Option<DiskConflictStatus>,
}

impl Default for SettingsV5State {
    /// Seeds Kode v5 defaults (`kode-dark`, `16px/25px`, `Default` density, `100%` scale).
    fn default() -> Self {
        Self {
            selected_theme_id: DEFAULT_THEME_ID.to_owned(),
            icon_theme: "seti".to_owned(),
            window_backdrop: "none".to_owned(),
            follow_system_theme: false,
            render_backend: "auto".to_owned(),
            cli_render_backend: false,
            font_config: EditorFontConfig::default(),
            italic_comments: true,
            render_whitespace: "selection".to_owned(),
            cursor_style: "line".to_owned(),
            ui_density: UiDensity::Default,
            ui_scale_pct: 100,
            ui_font_size: DEFAULT_UI_FONT_SIZE_PX,
            modules: ModuleFlags::default(),
            active_category: SettingsCategory16::General,
            disk_conflict: None,
        }
    }
}

impl SettingsV5State {
    /// Returns the typed backend preference corresponding to `render.backend`.
    pub(crate) fn render_backend_preference(&self) -> kpui::host::RenderBackendPreference {
        parse_render_backend_str(&self.render_backend)
            .unwrap_or(kpui::host::RenderBackendPreference::Auto)
    }

    /// Returns whether any v5 preference differs from factory defaults.
    #[allow(dead_code, reason = "Retained for legacy settings summaries")]
    pub(crate) fn has_modified_values(&self) -> bool {
        self.selected_theme_id != DEFAULT_THEME_ID
            || self.icon_theme != "seti"
            || self.window_backdrop != "none"
            || self.follow_system_theme
            || (!self.cli_render_backend && self.render_backend != "auto")
            || self.font_config != EditorFontConfig::default()
            || !self.italic_comments
            || self.render_whitespace != "selection"
            || self.cursor_style != "line"
            || self.ui_density != UiDensity::Default
            || self.ui_scale_pct != 100
            || self.ui_font_size != DEFAULT_UI_FONT_SIZE_PX
            || self.modules != ModuleFlags::default()
    }
}

/// Validates plugin theme identifiers shaped as `plugin:<plugin_id>:<theme_id>`.
fn is_plugin_theme_id(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    let Some(rest) = trimmed.strip_prefix("plugin:") else {
        return false;
    };
    let Some((plugin_id, theme_id)) = rest.split_once(':') else {
        return false;
    };
    kode_core::plugins::PluginId::parse(plugin_id).is_ok()
        && kode_core::plugins::validate_safe_contribution_id(theme_id).is_ok()
}

/// Normalizes `editor.renderWhitespace` to `"none" | "selection" | "all"`.
pub(crate) fn normalize_render_whitespace(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "none" => "none",
        "all" => "all",
        _ => "selection",
    }
}

/// Normalizes `editor.cursorStyle` to `"line" | "block" | "underline"`.
pub(crate) fn normalize_cursor_style(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "block" => "block",
        "underline" => "underline",
        _ => "line",
    }
}

/// Parses `"auto" | "gpu" | "cpu"` (case-insensitive) into `RenderBackendPreference`.
pub(crate) fn parse_render_backend_str(raw: &str) -> Option<kpui::host::RenderBackendPreference> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Some(kpui::host::RenderBackendPreference::Auto),
        "gpu" | "d3d11" => Some(kpui::host::RenderBackendPreference::Gpu),
        "cpu" | "software" => Some(kpui::host::RenderBackendPreference::Cpu),
        _ => None,
    }
}

/// Hydrates extended v5 fields from a parsed JSONC root object without failing on unknown keys.
#[allow(
    clippy::too_many_lines,
    reason = "One linear JSONC hydration pass keeps every v5 key in a single mapping"
)]
pub(crate) fn hydrate_v5(v5: &mut SettingsV5State, root: &JsonValue) {
    if let Some(theme_id) = root
        .get("workbench.colorTheme")
        .or_else(|| root.get("workbench.themeId"))
        .and_then(JsonValue::as_str)
        && (is_supported_theme_id(theme_id) || is_plugin_theme_id(theme_id))
    {
        v5.selected_theme_id = theme_id.trim().to_ascii_lowercase();
    }
    if let Some(icon_theme) = root.get("workbench.iconTheme").and_then(JsonValue::as_str) {
        v5.icon_theme = crate::icons::theme::IconThemeId::from_config(icon_theme)
            .as_str()
            .to_owned();
    }
    if let Some(backdrop) = root.get("window.backdrop").and_then(JsonValue::as_str) {
        v5.window_backdrop =
            crate::workbench_app::window_domain::WindowBackdropMode::from_config(backdrop)
                .as_str()
                .to_owned();
    }
    if let Some(follow) = root
        .get("workbench.followSystemTheme")
        .and_then(JsonValue::as_bool)
    {
        v5.follow_system_theme = follow;
    }
    if let Some(backend) = root.get("render.backend").and_then(JsonValue::as_str)
        && let Some(parsed) = parse_render_backend_str(backend)
    {
        v5.render_backend = match parsed {
            kpui::host::RenderBackendPreference::Gpu => "gpu",
            kpui::host::RenderBackendPreference::Cpu => "cpu",
            _ => "auto",
        }
        .to_owned();
    }
    if let Some(family) = root.get("editor.fontFamily").and_then(JsonValue::as_str)
        && !family.trim().is_empty()
    {
        v5.font_config.family = family.trim().to_owned();
    }
    if let Some(size) = root.get("editor.fontSize").and_then(JsonValue::as_u64) {
        let clamped = size.clamp(u64::from(FONT_SIZE_MIN_PX), u64::from(FONT_SIZE_MAX_PX)) as u8;
        v5.font_config = v5.font_config.clone().with_size_clamped(clamped);
    }
    if let Some(ligatures) = root
        .get("editor.fontLigatures")
        .and_then(JsonValue::as_bool)
    {
        v5.font_config.ligatures = ligatures;
    }
    if let Some(italic) = root
        .get("editor.italicComments")
        .and_then(JsonValue::as_bool)
    {
        v5.italic_comments = italic;
    }
    if let Some(ws) = root
        .get("editor.renderWhitespace")
        .and_then(JsonValue::as_str)
    {
        v5.render_whitespace = normalize_render_whitespace(ws).to_owned();
    }
    if let Some(cs) = root.get("editor.cursorStyle").and_then(JsonValue::as_str) {
        v5.cursor_style = normalize_cursor_style(cs).to_owned();
    }
    if let Some(density) = root.get("workbench.density").and_then(JsonValue::as_str) {
        v5.ui_density = match density.to_ascii_lowercase().as_str() {
            "compact" => UiDensity::Compact,
            "comfortable" => UiDensity::Comfortable,
            _ => UiDensity::Default,
        };
    }
    if let Some(raw_scale) = root.get("workbench.uiScale") {
        // Accept both canonical integer percentages (`75..=200`, e.g. `125`) and float scale
        // multipliers (`0.75..=2.0`, e.g. `1.25`) so hand-edited configs never silently drop zoom.
        if let Some(scale) = raw_scale.as_u64() {
            v5.ui_scale_pct = scale.clamp(75, 200) as u8;
        } else if let Some(factor) = raw_scale.as_f64()
            && factor.is_finite()
        {
            let pct = if factor <= 4.0 { factor * 100.0 } else { factor };
            v5.ui_scale_pct = pct.round().clamp(75.0, 200.0) as u8;
        }
    }
    if let Some(ui_font) = root.get("workbench.uiFontSize").and_then(JsonValue::as_u64) {
        v5.ui_font_size = ui_font.clamp(12, 16) as u8;
    }
    if let Some(v) = root.get("modules.git").and_then(JsonValue::as_bool) {
        v5.modules.git = v;
    }
    if let Some(v) = root.get("modules.terminal").and_then(JsonValue::as_bool) {
        v5.modules.terminal = v;
    }
    if let Some(v) = root.get("modules.lsp").and_then(JsonValue::as_bool) {
        v5.modules.lsp = v;
    }
    if let Some(v) = root.get("modules.plugins").and_then(JsonValue::as_bool) {
        v5.modules.plugins = v;
    }
    if let Some(v) = root.get("modules.debug").and_then(JsonValue::as_bool) {
        v5.modules.debug = v;
    }
    if let Some(v) = root.get("modules.remote").and_then(JsonValue::as_bool) {
        v5.modules.remote = v;
    }
    if let Some(v) = root.get("modules.ai").and_then(JsonValue::as_bool) {
        v5.modules.ai = v;
    }
}
