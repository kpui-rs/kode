// @author kongweiguang
#![deny(unsafe_code)]

//! Isolated Settings edits and conflict-safe publication of one JSONC document.

use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use kode_core::workbench::{JsoncParser, update_jsonc_setting};

use super::{SettingsState, SettingsWriteLock, hydrate_from_json, write_atomic};

#[path = "settings_draft_keymap.rs"]
mod keymap;

impl SettingsState {
    /// Prevents recursive snapshots from retaining an older dialog session.
    pub(crate) fn clone_without_session(&self) -> Self {
        let mut snapshot = self.clone();
        snapshot.draft_session = None;
        snapshot
    }

    /// Opens one session lazily so every entry point starts from current disk bytes.
    pub(crate) fn begin_draft(&mut self) -> Result<(), String> {
        match SettingsDraftSession::open(self) {
            Ok(session) => {
                self.draft_session = Some(Box::new(session));
                Ok(())
            }
            Err(error) => {
                self.draft_session =
                    Some(Box::new(SettingsDraftSession::failed(self, error.clone())));
                Err(error)
            }
        }
    }

    /// Applies a saved UI locale after startup hydration, without changing draft state.
    pub(crate) fn apply_saved_locale(&self) {
        if let Ok(root) = JsoncParser.parse(&self.jsonc_source)
            && let Some(locale) = root
                .get("workbench.locale")
                .and_then(|value| value.as_str())
        {
            crate::workbench_app::i18n::apply_locale_setting(locale);
        }
    }

    /// Exposes editable values only inside the Settings overlay.
    pub(crate) fn settings_view(&self) -> &Self {
        self.draft_session
            .as_deref()
            .map_or(self, |session| &session.draft)
    }
}

/// External bytes remain available until an explicit conflict resolution succeeds.
#[derive(Clone, Debug)]
pub(crate) struct SettingsDiskConflict {
    pub(crate) external_bytes: Option<Vec<u8>>,
}

/// A reversible theme preview, independent of the applied settings snapshot.
#[derive(Clone, Debug)]
pub(crate) struct SettingsThemePreview {
    pub(crate) theme: crate::workbench_app::theme::UiTheme,
    pub(crate) preset: String,
}

/// Owns the baseline, editable copy, preview, and pending disk conflict for one dialog.
#[derive(Clone, Debug)]
pub(crate) struct SettingsDraftSession {
    pub(crate) persisted_baseline: SettingsState,
    pub(crate) persisted_baseline_hash: u64,
    pub(crate) draft: SettingsState,
    pub(crate) live_preview_override: Option<SettingsThemePreview>,
    pub(crate) disk_conflict_state: Option<SettingsDiskConflict>,
    pub(crate) error: Option<String>,
    pub(crate) navigation:
        crate::workbench_app::emit::overlays::settings::schema::SettingsNavigation,
    pub(crate) keymap_baseline: crate::workbench_app::picker::key_recorder::UserKeymapFile,
    pub(crate) keymap_draft: crate::workbench_app::picker::key_recorder::UserKeymapFile,
    /// Locale that was active when the dialog opened, restored on Cancel.
    pub(crate) applied_locale: kode_core::i18n::LocaleId,
    baseline_bytes: Option<Vec<u8>>,
}

impl SettingsDraftSession {
    /// Captures current disk bytes and hydrates the snapshot when they changed since startup.
    pub(crate) fn open(settings: &SettingsState) -> Result<Self, String> {
        let bytes = read_optional(settings.file_path.as_deref())?;
        if settings.load_failed && (settings.file_path.is_none() || bytes.is_none()) {
            return Err(settings
                .last_error
                .clone()
                .unwrap_or_else(|| crate::workbench_app::i18n::tr("settings-draft-load-error")));
        }
        // Re-read a previously corrupt file so fixing it on disk restores Settings without restart.
        let baseline = if settings.load_failed || bytes != settings.observed_disk_bytes {
            hydrate_disk(settings, bytes.as_deref())?
        } else {
            settings.clone_without_session()
        };
        let keymap = baseline.stored_keymap(&Default::default());
        Ok(Self {
            persisted_baseline_hash: hash_disk(&bytes),
            draft: baseline.clone_without_session(),
            persisted_baseline: baseline,
            live_preview_override: None,
            disk_conflict_state: None,
            error: None,
            navigation: Default::default(),
            keymap_baseline: keymap.clone(),
            keymap_draft: keymap,
            applied_locale: crate::workbench_app::i18n::app_locale(),
            baseline_bytes: bytes,
        })
    }

    /// Keeps a read failure visible inside the dialog without permitting unsafe writes.
    pub(crate) fn failed(settings: &SettingsState, error: String) -> Self {
        let baseline = settings.clone_without_session();
        let bytes = baseline.observed_disk_bytes.clone();
        let keymap = baseline.stored_keymap(&Default::default());
        Self {
            persisted_baseline_hash: hash_disk(&bytes),
            draft: baseline.clone_without_session(),
            persisted_baseline: baseline,
            live_preview_override: None,
            disk_conflict_state: None,
            error: Some(error),
            navigation: Default::default(),
            keymap_baseline: keymap.clone(),
            keymap_draft: keymap,
            applied_locale: crate::workbench_app::i18n::app_locale(),
            baseline_bytes: bytes,
        }
    }

    /// Compares the edited document with its applied snapshot, excluding search and preview state.
    pub(crate) fn is_dirty(&self) -> bool {
        !same_preferences(&self.persisted_baseline, &self.draft)
            || self.keymap_draft != self.keymap_baseline
    }

    /// Creates only a missing baseline file and never publishes pending draft edits.
    pub(crate) fn ensure_editor_file(&mut self) -> Result<PathBuf, String> {
        let path = self
            .persisted_baseline
            .file_path
            .clone()
            .or_else(SettingsState::default_settings_path)
            .ok_or_else(|| crate::workbench_app::i18n::tr("settings-draft-no-path"))?;
        let _lock = SettingsWriteLock::acquire(&path)
            .map_err(|error| draft_error("settings-draft-write-error", &error))?;
        if read_optional(Some(&path))?.is_none() {
            if self.baseline_bytes.is_some() {
                self.disk_conflict_state = Some(SettingsDiskConflict {
                    external_bytes: None,
                });
                return Err(crate::workbench_app::i18n::tr("settings-disk-conflict"));
            }
            let bytes = self.persisted_baseline.jsonc_source.as_bytes();
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                        drop(file);
                        let _ = std::fs::remove_file(&path);
                        return Err(draft_error(
                            "settings-draft-write-error",
                            &error.to_string(),
                        ));
                    }
                    let created = Some(bytes.to_vec());
                    self.persisted_baseline_hash = hash_disk(&created);
                    self.baseline_bytes.clone_from(&created);
                    self.persisted_baseline
                        .observed_disk_bytes
                        .clone_from(&created);
                    self.draft.observed_disk_bytes = created;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(draft_error(
                        "settings-draft-write-error",
                        &error.to_string(),
                    ));
                }
            }
        }
        self.persisted_baseline.file_path = Some(path.clone());
        self.draft.file_path = Some(path.clone());
        Ok(path)
    }

    /// Updates the in-memory JSONC buffer and typed fields without touching the filesystem.
    pub(crate) fn edit(&mut self, key: &str, literal: &str) -> Result<(), String> {
        if self.draft.load_failed {
            return Err(self
                .draft
                .last_error
                .clone()
                .unwrap_or_else(|| crate::workbench_app::i18n::tr("settings-draft-load-error")));
        }
        let source = update_jsonc_setting(&self.draft.jsonc_source, key, literal)
            .map_err(|error| draft_error("settings-draft-edit-error", &format!("{error:?}")))?;
        let parsed = JsoncParser
            .parse(&source)
            .map_err(|error| draft_error("settings-draft-parse-error", &error.to_string()))?;
        self.draft.jsonc_source = source;
        hydrate_from_json(&mut self.draft, &parsed);
        self.draft.last_updated_key = Some(key.to_owned());
        self.error = None;
        Ok(())
    }

    /// Records the actual palette preview while retaining the applied theme in the baseline.
    pub(crate) fn preview_theme(&mut self) {
        self.live_preview_override = Some(SettingsThemePreview {
            theme: self.draft.theme,
            preset: self.draft.v5.selected_theme_id.clone(),
        });
    }

    /// Re-reads under the cross-window lock and publishes only if the baseline is still current.
    pub(crate) fn apply(&mut self) -> bool {
        if !self.is_dirty() {
            self.error = None;
            return true;
        }
        match self.publish(false) {
            Ok(applied) => applied,
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    /// Backs up the conflicting bytes and overwrites only the exact version the user reviewed.
    pub(crate) fn overwrite(&mut self) -> bool {
        if self.disk_conflict_state.is_none() {
            return false;
        }
        match self.publish(true) {
            Ok(applied) => applied,
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    /// Discards the draft and adopts the newest parseable disk contents without writing them.
    pub(crate) fn reload_disk(&mut self) -> bool {
        let result =
            read_optional(self.persisted_baseline.file_path.as_deref()).and_then(|bytes| {
                hydrate_disk(&self.persisted_baseline, bytes.as_deref()).map(|s| (bytes, s))
            });
        match result {
            Ok((bytes, settings)) => {
                self.persisted_baseline_hash = hash_disk(&bytes);
                self.baseline_bytes = bytes;
                self.keymap_baseline = settings.stored_keymap(&Default::default());
                self.keymap_draft.clone_from(&self.keymap_baseline);
                self.persisted_baseline = settings.clone_without_session();
                self.draft = settings;
                self.live_preview_override = None;
                self.disk_conflict_state = None;
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    /// Dismisses the banner while retaining the old baseline for the next conflict check.
    pub(crate) fn keep_editing(&mut self) {
        self.disk_conflict_state = None;
        self.error = None;
    }

    /// Restores only edits made since the most recent successful application.
    pub(crate) fn cancel(&mut self) {
        self.draft = self.persisted_baseline.clone_without_session();
        self.keymap_draft.clone_from(&self.keymap_baseline);
        self.live_preview_override = None;
        self.disk_conflict_state = None;
        self.error = None;
    }

    /// Publishes with a locked compare and preserves external content in a unique backup.
    fn publish(&mut self, overwrite: bool) -> Result<bool, String> {
        let path = self
            .persisted_baseline
            .file_path
            .clone()
            .ok_or_else(|| crate::workbench_app::i18n::tr("settings-draft-no-path"))?;
        let _lock = SettingsWriteLock::acquire(&path)
            .map_err(|error| draft_error("settings-draft-write-error", &error))?;
        let current = read_optional(Some(&path))?;
        let expected = if overwrite {
            self.disk_conflict_state
                .as_ref()
                .and_then(|c| c.external_bytes.as_ref())
        } else {
            self.baseline_bytes.as_ref()
        };
        if current.as_ref() != expected
            || (!overwrite && hash_disk(&current) != self.persisted_baseline_hash)
        {
            self.disk_conflict_state = Some(SettingsDiskConflict {
                external_bytes: current,
            });
            self.error = None;
            return Ok(false);
        }
        if overwrite && let Some(bytes) = current.as_deref() {
            backup_conflict(&path, bytes)?;
        }
        JsoncParser
            .parse(&self.draft.jsonc_source)
            .map_err(|error| draft_error("settings-draft-parse-error", &error.to_string()))?;
        write_atomic(&path, self.draft.jsonc_source.as_bytes())
            .map_err(|error| draft_error("settings-draft-write-error", &error))?;
        let bytes = Some(self.draft.jsonc_source.as_bytes().to_vec());
        self.draft.observed_disk_bytes.clone_from(&bytes);
        self.draft.file_path = Some(path);
        self.persisted_baseline = self.draft.clone_without_session();
        self.keymap_baseline = self.keymap_draft.clone();
        self.persisted_baseline_hash = hash_disk(&bytes);
        self.baseline_bytes = bytes;
        self.live_preview_override = None;
        self.disk_conflict_state = None;
        self.error = None;
        Ok(true)
    }
}

/// Compares effective preferences so toggling a default off and back on clears Apply.
fn same_preferences(a: &SettingsState, b: &SettingsState) -> bool {
    a.theme == b.theme
        && a.font_size == b.font_size
        && a.statusbar_visibility == b.statusbar_visibility
        && a.tab_size == b.tab_size
        && a.word_wrap == b.word_wrap
        && a.line_numbers == b.line_numbers
        && a.auto_save == b.auto_save
        && a.trim_trailing_whitespace_on_save == b.trim_trailing_whitespace_on_save
        && a.insert_final_newline == b.insert_final_newline
        && a.terminal_shell == b.terminal_shell
        && a.confirm_close == b.confirm_close
        && a.respect_ignore_rules == b.respect_ignore_rules
        && a.explorer_auto_reveal == b.explorer_auto_reveal
        && a.explorer_sort_by == b.explorer_sort_by
        && a.explorer_folders_first == b.explorer_folders_first
        && a.git_auto_refresh == b.git_auto_refresh
        && a.git_allow_repository_hooks == b.git_allow_repository_hooks
        && a.lsp_enabled == b.lsp_enabled
        && a.plugins_auto_activate == b.plugins_auto_activate
        && a.v5.selected_theme_id == b.v5.selected_theme_id
        && a.v5.follow_system_theme == b.v5.follow_system_theme
        && a.v5.render_backend == b.v5.render_backend
        && a.v5.icon_theme == b.v5.icon_theme
        && a.v5.font_config.family == b.v5.font_config.family
        && a.v5.font_config.ligatures == b.v5.font_config.ligatures
        && a.v5.render_whitespace == b.v5.render_whitespace
        && a.v5.cursor_style == b.v5.cursor_style
        && a.v5.ui_scale_pct == b.v5.ui_scale_pct
        && a.v5.ui_font_size == b.v5.ui_font_size
        && locale_value(a) == locale_value(b)
        && lsp_disabled_languages(a) == lsp_disabled_languages(b)
        && format_on_save_value(a) == format_on_save_value(b)
        && plugin_settings_value(a) == plugin_settings_value(b)
}

/// Extracts typed `"pluginSettings"` overrides so Apply persists plugin preference edits.
fn plugin_settings_value(
    settings: &SettingsState,
) -> crate::workbench_app::shell_state::plugins_config::PluginSettingsValues {
    crate::workbench_app::shell_state::plugins_config::PluginSettingsValues::hydrate_from_jsonc(
        &settings.jsonc_source,
    )
}

/// Extracts normalized per-language LSP opt-outs so Apply persists JSONC-only toggles.
fn lsp_disabled_languages(settings: &SettingsState) -> std::collections::BTreeSet<String> {
    super::lsp_config::LspLanguageConfig::hydrate_from_jsonc(&settings.jsonc_source)
        .disabled_languages
}

/// Extracts `editor.formatOnSave` so Apply persists formatting toggle changes.
fn format_on_save_value(settings: &SettingsState) -> bool {
    super::lsp_config::FormatterConfig::hydrate_from_jsonc(&settings.jsonc_source).format_on_save
}

/// Treats an absent locale as the current effective locale for dirty-state comparison.
fn locale_value(settings: &SettingsState) -> String {
    JsoncParser
        .parse(&settings.jsonc_source)
        .ok()
        .and_then(|root| {
            root.get("workbench.locale")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| match crate::workbench_app::i18n::app_locale() {
            kode_core::i18n::LocaleId::ZhCn => "zh-CN".to_owned(),
            _ => "en-US".to_owned(),
        })
}

/// Reads missing and present files distinctly so deletion is also a conflict.
fn read_optional(path: Option<&Path>) -> Result<Option<Vec<u8>>, String> {
    let Some(path) = path else { return Ok(None) };
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(draft_error("settings-draft-read-error", &error.to_string())),
    }
}

/// Hydrates a fresh value so removed keys revert to defaults instead of retaining stale values.
fn hydrate_disk(reference: &SettingsState, bytes: Option<&[u8]>) -> Result<SettingsState, String> {
    let mut settings = SettingsState {
        file_path: reference.file_path.clone(),
        lsp_status_label: reference.lsp_status_label.clone(),
        ..SettingsState::default()
    };
    if let Some(bytes) = bytes {
        let source = std::str::from_utf8(bytes)
            .map_err(|error| draft_error("settings-draft-parse-error", &error.to_string()))?;
        let parsed = JsoncParser
            .parse(source)
            .map_err(|error| draft_error("settings-draft-parse-error", &error.to_string()))?;
        settings.jsonc_source = source.to_owned();
        settings.observed_disk_bytes = Some(bytes.to_vec());
        hydrate_from_json(&mut settings, &parsed);
    }
    Ok(settings)
}

/// Formats localized recovery feedback while retaining the operating system's diagnostic detail.
fn draft_error(key: &str, detail: &str) -> String {
    crate::workbench_app::i18n::tr_args(key, &[("detail", kode_core::i18n::ArgValue::Str(detail))])
}

/// Hashes the presence marker and bytes; equality is additionally checked byte-for-byte.
fn hash_disk(bytes: &Option<Vec<u8>>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Creates a unique sibling backup without replacing an earlier conflict recovery file.
fn backup_conflict(path: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let seq = super::NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(
        ".{stamp}-{}-{seq}.conflict.jsonc",
        std::process::id()
    ));
    let backup = PathBuf::from(name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
        .map_err(|error| draft_error("settings-draft-backup-error", &error.to_string()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| draft_error("settings-draft-backup-error", &error.to_string()))?;
    Ok(backup)
}

#[cfg(test)]
#[path = "settings_draft_tests.rs"]
mod tests;
