// @author kongweiguang
#![deny(unsafe_code)]

//! Live Settings state backed by comment-preserving JSONC editing.

mod jsonc_reset;
pub(crate) mod lsp_config;
#[path = "settings_draft.rs"]
pub(crate) mod settings_draft;
mod settings_v5;
pub(crate) use self::settings_v5::{
    DEFAULT_UI_FONT_SIZE_PX, UI_FONT_SIZE_PRESETS, UI_ZOOM_PRESETS,
};

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::workbench::{JsoncParser, update_jsonc_setting};

use crate::workbench_app::theme::UiTheme;

/// Default comment-preserving settings document mutated through `update_jsonc_setting`.
const DEFAULT_JSONC: &str = "{\n  // Kode user preferences (comments are preserved on save)\n  \"workbench.theme\": \"dark\",\n  \"editor.fontSize\": 14,\n  \"editor.tabSize\": 4,\n  \"editor.wordWrap\": false,\n  \"editor.lineNumbers\": true,\n  \"terminal.confirmClose\": \"running\",\n  \"search.respectIgnoreFiles\": true,\n  \"git.autoRefresh\": true,\n  \"lsp.enabled\": false,\n  \"plugins.autoActivate\": false\n}\n";

static NEXT_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Terminal shell options surfaced in Settings -> Terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalShellChoice {
    Pwsh,
    Cmd,
    Sh,
}

impl TerminalShellChoice {
    /// Returns the JSON string literal persisted for `terminal.shell`.
    pub(crate) const fn command(self) -> &'static str {
        match self {
            Self::Pwsh => "pwsh",
            Self::Cmd => "cmd.exe",
            Self::Sh => "/bin/sh",
        }
    }

    /// Returns the concise UI label.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Pwsh => "pwsh",
            Self::Cmd => "cmd",
            Self::Sh => "sh",
        }
    }
}

/// Terminal close confirmation policy surfaced in Settings -> Terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ConfirmCloseChoice {
    #[default]
    Running,
    Always,
    Never,
}

impl ConfirmCloseChoice {
    /// Returns the persisted JSON literal value.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Always => "always",
            Self::Never => "never",
        }
    }

    /// Returns the localized pill label.
    pub(crate) fn label(self) -> String {
        crate::workbench_app::i18n::tr(match self {
            Self::Running => "common-confirm-close-running",
            Self::Always => "common-confirm-close-always",
            Self::Never => "common-confirm-close-never",
        })
    }
}

/// Mutable state for the seven-category Settings overlay.
#[derive(Clone, Debug)]
pub(crate) struct SettingsState {
    pub(crate) search_query: String,
    pub(crate) search_focused: bool,
    /// True after `Ctrl+A` selects all text inside the Settings search input.
    pub(crate) search_select_all: bool,
    /// Isolated filter state for the Settings -> Keymap inline shortcut filter box.
    pub(crate) keymap_filter: settings_v5::KeymapFilterState,
    /// True while the editor font-size text field owns the shared text input slot.
    pub(crate) font_size_editing: bool,
    /// Search text preserved while the numeric field temporarily reuses the input buffer.
    pub(crate) font_size_saved_query: String,
    /// Shows the supported `editor.fontSize` range after an empty or invalid blur.
    pub(crate) font_size_show_range: bool,
    pub(crate) theme: UiTheme,
    pub(crate) font_size: u8,
    pub(crate) statusbar_visibility: super::statusbar_prefs::StatusbarVisibility,
    pub(crate) tab_size: u8,
    pub(crate) word_wrap: bool,
    pub(crate) line_numbers: bool,
    pub(crate) auto_save: bool,
    pub(crate) trim_trailing_whitespace_on_save: bool,
    pub(crate) insert_final_newline: bool,
    pub(crate) terminal_shell: TerminalShellChoice,
    pub(crate) confirm_close: ConfirmCloseChoice,
    pub(crate) respect_ignore_rules: bool,
    pub(crate) explorer_auto_reveal: bool,
    pub(crate) explorer_sort_by: crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode,
    pub(crate) explorer_folders_first: bool,
    pub(crate) git_auto_refresh: bool,
    pub(crate) git_allow_repository_hooks: bool,
    pub(crate) lsp_enabled: bool,
    pub(crate) plugins_auto_activate: bool,
    pub(crate) lsp_status_label: String,
    pub(crate) jsonc_source: String,
    pub(crate) file_path: Option<PathBuf>,
    pub(crate) load_failed: bool,
    pub(crate) observed_disk_bytes: Option<Vec<u8>>,
    pub(crate) last_updated_key: Option<String>,
    pub(crate) last_error: Option<String>,
    pub(crate) draft_session: Option<Box<settings_draft::SettingsDraftSession>>,
    pub(crate) open_dropdown: Option<crate::workbench_app::emit::overlays::settings::dropdown::SettingsDropdownId>,
    pub(crate) v5: settings_v5::SettingsV5State,
}

impl Default for SettingsState {
    /// Seeds practical defaults for an immediately usable workspace.
    fn default() -> Self {
        Self {
            search_query: String::new(),
            search_focused: false,
            search_select_all: false,
            keymap_filter: settings_v5::KeymapFilterState::default(),
            font_size_editing: false,
            font_size_saved_query: String::new(),
            font_size_show_range: false,
            theme: UiTheme::Dark,
            font_size: super::statusbar_prefs::DEFAULT_CODE_FONT_SIZE_PX,
            statusbar_visibility: super::statusbar_prefs::StatusbarVisibility::all_visible(),
            tab_size: 4,
            word_wrap: false,
            line_numbers: true,
            auto_save: false,
            trim_trailing_whitespace_on_save: false,
            insert_final_newline: false,
            terminal_shell: if cfg!(windows) {
                TerminalShellChoice::Pwsh
            } else {
                TerminalShellChoice::Sh
            },
            confirm_close: ConfirmCloseChoice::Running,
            respect_ignore_rules: true, explorer_auto_reveal: false,
            explorer_sort_by: crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode::Name,
            explorer_folders_first: true,
            git_auto_refresh: true,
            git_allow_repository_hooks: false,
            lsp_enabled: false,
            plugins_auto_activate: false,
            lsp_status_label: crate::workbench_app::i18n::tr("common-lsp-status-idle"),
            jsonc_source: DEFAULT_JSONC.to_string(),
            file_path: None,
            load_failed: false,
            observed_disk_bytes: None,
            last_updated_key: None,
            last_error: None,
            draft_session: None,
            open_dropdown: None,
            v5: settings_v5::SettingsV5State::default(),
        }
    }
}

impl SettingsState {
    /// Resolves the production user settings path without ever writing inside the workspace repo.
    ///
    /// Under `cfg(test)`, only an explicit `KODE_SETTINGS_PATH` override is honored so unit tests
    /// never read, race on, or pollute the developer's real user configuration directory.
    pub(crate) fn default_settings_path() -> Option<PathBuf> {
        if let Some(override_path) = std::env::var_os("KODE_SETTINGS_PATH")
            && !override_path.is_empty()
        {
            return Some(PathBuf::from(override_path));
        }
        #[cfg(test)]
        {
            None
        }
        #[cfg(not(test))]
        {
            kode_core::workbench::resolve_user_data_dir().map(|dir| dir.join("settings.jsonc"))
        }
    }

    /// Attaches a persistence path so subsequent mutations save atomically to disk.
    pub(crate) fn with_file_path(mut self, path: PathBuf) -> Self {
        self.file_path = Some(path);
        self
    }

    /// Loads and hydrates user settings from a comment-preserving JSONC file.
    pub(crate) fn load_from_file(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read(path).map_err(|error| format!("settings read failed: {error}"))?;
        let source = String::from_utf8(raw.clone()).map_err(|error| {
            let msg = error.to_string();
            crate::workbench_app::i18n::tr_args(
                "settings-err-utf8-decode",
                &[("err", kode_core::i18n::ArgValue::Str(&msg))],
            )
        })?;
        let parsed = JsoncParser.parse(&source).map_err(|error| {
            let msg = error.to_string();
            crate::workbench_app::i18n::tr_args(
                "settings-err-jsonc-parse",
                &[("err", kode_core::i18n::ArgValue::Str(&msg))],
            )
        })?;
        let mut settings = Self {
            jsonc_source: source,
            file_path: Some(path.to_path_buf()),
            load_failed: false,
            observed_disk_bytes: Some(raw),
            ..Self::default()
        };
        hydrate_from_json(&mut settings, &parsed);
        Ok(settings)
    }

    /// Loads settings from `path`, backing up corrupt JSONC files to `.corrupt.bak`.
    pub(crate) fn load_from_startup_path(path: &Path) -> Self {
        let mut loaded = if !path.exists() {
            Self::default().with_file_path(path.to_path_buf())
        } else {
            Self::load_from_file(path).unwrap_or_else(|error| {
                let _ = crate::ops_recovery::recover_corrupt_settings_file(path, &error);
                let mut fb = Self::default().with_file_path(path.to_path_buf());
                fb.load_failed = true;
                fb.last_error = Some(error);
                fb
            })
        };
        if crate::ops_recovery::is_safe_mode() {
            loaded.plugins_auto_activate = false;
        }
        loaded
    }

    /// Loads user settings from `default_settings_path()` when configured, preserving the path.
    pub(crate) fn load_startup() -> Self {
        let loaded = Self::default_settings_path()
            .map_or_else(Self::default, |p| Self::load_from_startup_path(&p));
        loaded.apply_saved_locale();
        loaded
    }

    /// Updates one JSONC key in-place while preserving comments and external edits.
    pub(crate) fn apply_jsonc_update(
        &mut self,
        key: &str,
        json_literal: &str,
    ) -> Result<(), String> {
        if self.load_failed {
            let detail = self
                .last_error
                .as_deref()
                .unwrap_or("settings parse failed");
            let msg = crate::workbench_app::i18n::tr_args(
                "common-settings-parse-err",
                &[("detail", kode_core::i18n::ArgValue::Str(detail))],
            );
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        // Serialize the full read-modify-publish cycle across windows via an OS file lock.
        let _write_lock = match self.file_path.as_deref() {
            Some(path) => Some(SettingsWriteLock::acquire(path).inspect_err(|error| {
                self.last_error = Some(error.clone());
            })?),
            None => None,
        };
        let (base, merged_from_disk) = self.resolve_write_base().inspect_err(|error| {
            self.last_error = Some(error.clone());
        })?;
        let updated = update_jsonc_setting(&base, key, json_literal).map_err(|error| {
            let detail = format!("{error:?}");
            crate::workbench_app::i18n::tr_args(
                "settings-err-jsonc-update",
                &[
                    ("key", kode_core::i18n::ArgValue::Str(key)),
                    ("detail", kode_core::i18n::ArgValue::Str(&detail)),
                ],
            )
        })?;
        if let Some(path) = self.file_path.as_deref() {
            write_atomic(path, updated.as_bytes()).inspect_err(|error| {
                self.last_error = Some(error.clone());
            })?;
            self.observed_disk_bytes = Some(updated.as_bytes().to_vec());
        }
        self.jsonc_source = updated;
        if merged_from_disk && let Ok(parsed) = JsoncParser.parse(&self.jsonc_source) {
            hydrate_from_json(self, &parsed);
        }
        self.last_updated_key = Some(key.to_string());
        self.last_error = None;
        Ok(())
    }

    /// Re-reads disk bytes when configured, re-parsing if the file changed externally.
    fn resolve_write_base(&self) -> Result<(String, bool), String> {
        let Some(path) = self.file_path.as_deref() else {
            return Ok((self.jsonc_source.clone(), false));
        };
        let disk_bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok((self.jsonc_source.clone(), false));
            }
            Err(error) => return Err(format!("settings read before write failed: {error}")),
        };
        if self.observed_disk_bytes.as_deref() == Some(disk_bytes.as_slice()) {
            return Ok((self.jsonc_source.clone(), false));
        }
        let source = String::from_utf8(disk_bytes).map_err(|error| {
            let msg = error.to_string();
            crate::workbench_app::i18n::tr_args(
                "settings-err-external-utf8",
                &[("err", kode_core::i18n::ArgValue::Str(&msg))],
            )
        })?;
        JsoncParser.parse(&source).map_err(|error| {
            let msg = error.to_string();
            crate::workbench_app::i18n::tr_args(
                "settings-err-external-jsonc",
                &[("err", kode_core::i18n::ArgValue::Str(&msg))],
            )
        })?;
        Ok((source, true))
    }

    /// Atomically persists the comment-preserving JSONC buffer via unique sibling temp + rename.
    pub(crate) fn persist_to_file(&self, path: &Path) -> Result<(), String> {
        let _write_lock = SettingsWriteLock::acquire(path)?;
        write_atomic(path, self.jsonc_source.as_bytes())
    }
}

/// Writes `bytes` atomically to `path` via a unique sibling temp file, sync, and rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("settings directory creation failed: {error}"))?;
    }
    let seq = NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("settings.jsonc");
    let tmp = path.with_file_name(format!("{file_name}.{}.{seq}.tmp", std::process::id()));
    let write_result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("settings temp write failed: {error}"));
    }
    if let Err(error) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("settings atomic publish failed: {error}"));
    }
    Ok(())
}

/// Hydrates all supported typed fields from a parsed JSONC root object.
fn hydrate_from_json(settings: &mut SettingsState, root: &kode_core::workbench::JsonValue) {
    if let Some(theme) = root.get("workbench.theme").and_then(|v| v.as_str()) {
        settings.theme = if theme.eq_ignore_ascii_case("light") {
            UiTheme::Light
        } else {
            UiTheme::Dark
        };
    }
    if let Some(font) = root.get("editor.fontSize").and_then(|v| v.as_u64()) {
        settings.font_size = font.clamp(12, 24) as u8;
    }
    settings.statusbar_visibility = super::statusbar_prefs::hydrate_statusbar_visibility(root);
    if let Some(tab) = root.get("editor.tabSize").and_then(|v| v.as_u64()) {
        settings.tab_size = match tab { 2 => 2, 8 => 8, _ => 4 };
    }
    if let Some(v) = root.get("editor.wordWrap").and_then(|v| v.as_bool()) { settings.word_wrap = v; }
    if let Some(v) = root.get("editor.lineNumbers").and_then(|v| v.as_bool()) { settings.line_numbers = v; }
    if let Some(v) = root.get("editor.trimTrailingWhitespaceOnSave").and_then(|v| v.as_bool()) { settings.trim_trailing_whitespace_on_save = v; }
    if let Some(v) = root.get("editor.insertFinalNewline").and_then(|v| v.as_bool()) { settings.insert_final_newline = v; }
    if let Some(raw) = root.get("files.autoSave") {
        if let Some(v) = raw.as_bool() { settings.auto_save = v; }
        else if let Some(s) = raw.as_str() {
            settings.auto_save = crate::workbench_app::controller::editor_ops::AutoSaveMode::parse(s).saves_on_focus_or_tab_change();
        }
    }
    if let Some(shell) = root.get("terminal.shell").and_then(|v| v.as_str()) {
        settings.terminal_shell = match shell.to_ascii_lowercase().as_str() {
            "pwsh" | "pwsh.exe" => TerminalShellChoice::Pwsh,
            "cmd" | "cmd.exe" => TerminalShellChoice::Cmd,
            "sh" | "/bin/sh" => TerminalShellChoice::Sh,
            _ => settings.terminal_shell,
        };
    }
    if let Some(confirm) = root.get("terminal.confirmClose").and_then(|v| v.as_str()) {
        settings.confirm_close = match confirm.to_ascii_lowercase().as_str() {
            "always" => ConfirmCloseChoice::Always,
            "never" => ConfirmCloseChoice::Never,
            _ => ConfirmCloseChoice::Running,
        };
    }
    if let Some(v) = root.get("search.respectIgnoreFiles").and_then(|v| v.as_bool()) { settings.respect_ignore_rules = v; }
    if let Some(v) = root.get("explorer.autoReveal").and_then(|v| v.as_bool()) { settings.explorer_auto_reveal = v; }
    settings_v5::hydrate_explorer_view_settings(settings, root);
    if let Some(v) = root.get("git.autoRefresh").and_then(|v| v.as_bool()) { settings.git_auto_refresh = v; }
    if let Some(v) = root.get("git.allowRepositoryHooks").and_then(|v| v.as_bool()) { settings.git_allow_repository_hooks = v; }
    if let Some(v) = root.get("lsp.enabled").and_then(|v| v.as_bool()) {
        settings.lsp_enabled = v;
    }
    if let Some(v) = root.get("plugins.autoActivate").and_then(|v| v.as_bool()) {
        settings.plugins_auto_activate = v;
    }
    settings_v5::hydrate_v5(&mut settings.v5, root);
    crate::workbench_app::theme::system_theme::resolve_hydrated_theme(
        settings.v5.follow_system_theme,
        &mut settings.v5.selected_theme_id,
        &mut settings.theme,
    );
}

/// OS-managed exclusive sibling lockfile guard that serializes cross-window settings writes.
struct SettingsWriteLock {
    file: std::fs::File,
}

impl SettingsWriteLock {
    /// Acquires an exclusive OS lock on `<path>.lock` with bounded retry.
    ///
    /// Keeps `<path>.lock` on disk after drop so concurrent writers always contend on the same
    /// file identity while the OS releases the lock automatically on drop or process exit.
    fn acquire(settings_path: &Path) -> Result<Self, String> {
        if let Some(parent) = settings_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("settings directory creation failed: {error}"))?;
        }
        let mut os = settings_path.as_os_str().to_os_string();
        os.push(".lock");
        let lock_path = PathBuf::from(os);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|error| format!("settings lock open failed: {error}"))?;
        const MAX_ATTEMPTS: usize = 25;
        const RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(10);
        for attempt in 0..MAX_ATTEMPTS {
            match file.try_lock() {
                Ok(()) => return Ok(Self { file }),
                Err(std::fs::TryLockError::WouldBlock) => {
                    if attempt + 1 < MAX_ATTEMPTS {
                        std::thread::sleep(RETRY_DELAY);
                    }
                }
                Err(std::fs::TryLockError::Error(error)) => {
                    return Err(format!("settings lock acquire failed: {error}"));
                }
            }
        }
        Err(format!(
            "settings write conflict: lockfile {} remained busy after {MAX_ATTEMPTS} attempts",
            lock_path.display()
        ))
    }
}

impl Drop for SettingsWriteLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests;
