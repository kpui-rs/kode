// @author kongweiguang
#![deny(unsafe_code)]

//! Keymap snapshots share the settings draft transaction and JSONC document.

use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::picker::key_recorder::{RecordedBinding, UserKeymapFile};
use kode_core::workbench::JsoncParser;

use super::{SettingsDraftSession, SettingsState};

impl SettingsState {
    /// Restores only recognized saved keymap data and keeps legacy live overrides as fallback.
    pub(crate) fn stored_keymap(&self, fallback: &UserKeymapFile) -> UserKeymapFile {
        let Ok(root) = JsoncParser.parse(&self.jsonc_source) else {
            return fallback.clone();
        };
        let mut keymap = fallback.clone();
        let preset = root.get("keyboard.preset").and_then(|value| value.as_str());
        if let Some(preset) = preset {
            keymap.preset = KeymapPreset::from_id(preset);
        }
        let Some(saved) = root.get("keyboard.keymap") else {
            return keymap;
        };
        if preset.is_none()
            && let Some(preset) = saved.get("preset").and_then(|value| value.as_str())
        {
            keymap.preset = KeymapPreset::from_id(preset);
        }
        if let Some(bindings) = saved.get("bindings").and_then(|value| value.as_array()) {
            keymap.overrides = bindings
                .iter()
                .filter_map(|entry| {
                    Some(RecordedBinding {
                        action_id: entry.get("action")?.as_str()?.to_owned(),
                        chord: entry.get("chord")?.as_str()?.to_owned(),
                        when: entry
                            .get("when")
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .to_owned(),
                    })
                })
                .collect();
        }
        keymap
    }
}

impl SettingsDraftSession {
    /// Captures the currently applied shortcuts without mutating the running keymap.
    pub(crate) fn initialize_keymap(&mut self, live: UserKeymapFile) {
        let value = self.persisted_baseline.stored_keymap(&live);
        self.keymap_baseline = value.clone();
        self.keymap_draft = value;
    }

    /// Edits keymap fields as one draft operation so failed JSONC edits cannot split state.
    pub(crate) fn update_keymap(&mut self, next: UserKeymapFile) -> Result<(), String> {
        let before = self.draft.clone_without_session();
        let result = self
            .edit("keyboard.preset", &format!("\"{}\"", next.preset.id()))
            .and_then(|()| self.edit("keyboard.keymap", &next.to_json()));
        if let Err(error) = result {
            self.draft = before;
            return Err(error);
        }
        self.keymap_draft = next;
        Ok(())
    }
}
