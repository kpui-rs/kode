// @author kongweiguang
#![deny(unsafe_code)]

//! Dedicated editor entry for the configured user settings file.

use kode_core::services::OpenDocument;

use super::KodeWorkbench;
use crate::workbench_app::shell_state::SettingsState;

impl KodeWorkbench {
    /// Opens the configured settings file without broadening workspace file access.
    pub(crate) fn open_settings_file(
        &mut self,
        settings: &SettingsState,
    ) -> Result<OpenDocument, String> {
        let configured = settings
            .file_path
            .as_deref()
            .ok_or_else(|| "settings file path is unavailable".to_owned())?;
        let path = std::fs::canonicalize(configured)
            .map_err(|error| format!("settings file could not be opened: {error}"))?;
        if !path.is_file() {
            return Err("settings path is not a file".to_owned());
        }
        let label = path.strip_prefix(&self.root).map_or_else(
            |_| configured.to_string_lossy().replace('\\', "/"),
            |relative| relative.to_string_lossy().replace('\\', "/"),
        );
        let opened = match self
            .registry
            .focus_existing_file(&path)
            .map_err(|error| format!("settings tab could not be focused: {error}"))?
        {
            Some(existing) => existing,
            None => {
                let opened = self
                    .registry
                    .open_file(&path, label)
                    .map_err(|error| format!("settings buffer could not be opened: {error}"))?;
                self.record_document_disk_stamp(opened.document_id(), &path);
                opened
            }
        };
        self.refresh_active_document_with_git(false)?;
        self.sync_cursor_from_active_view();
        Ok(opened)
    }

    /// Reloads only the active settings tab after a successful Settings publication.
    pub(crate) fn refresh_open_settings_file(&mut self, settings: &SettingsState) {
        let configured = settings
            .file_path
            .as_deref()
            .and_then(|path| std::fs::canonicalize(path).ok());
        let active = self
            .active_tab()
            .and_then(|tab| tab.buffer().metadata().path())
            .map(std::path::Path::to_path_buf);
        if configured.is_some() && configured == active {
            let _ = self.poll_active_external_reload();
        }
    }
}
