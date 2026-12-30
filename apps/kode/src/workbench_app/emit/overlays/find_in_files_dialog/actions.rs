// @author kongweiguang
#![deny(unsafe_code)]

//! High-bit encoded action payloads for compact Find/Replace modal header, input, and footer controls.
//!
//! Uses a disjoint high-bit namespace on the existing `search_dismiss_hit` `u64` route so modal-local
//! toggles avoid adding variants to shared workbench command enums.

/// Bit tag separating modal-local controls from 1-based interned location IDs.
const MODAL_ACTION_TAG: u64 = 1_u64 << 63;

/// Common file mask presets shown inside the header dropdown menu.
pub(crate) const FILE_MASK_PRESETS: [&str; 6] = [
    "*.rs",
    "*.toml",
    "*.md",
    "*.json",
    "*.ts, *.js",
    "*.*",
];

/// Modal-local control actions routed through `SearchDismissHit` when tagged with `MODAL_ACTION_TAG`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FindModalAction {
    /// Click on the translucent backdrop; respects `pinned` and closes open header menus first.
    ScrimDismiss,
    /// Toggles the header `File mask:` checkbox while preserving the last non-empty glob.
    ToggleFileMask,
    /// Toggles the compact preset dropdown anchored beneath the file mask input.
    ToggleFileMaskMenu,
    /// Applies one preset glob from `FILE_MASK_PRESETS` and enables `File mask:`.
    SetFileMaskPreset(u8),
    /// Toggles the compact filter options popover anchored beneath the header funnel button.
    ToggleFilterMenu,
    /// Applies or clears quick exclude glob presets (`0 = target/**`, `1 = node_modules/**`, `2 = clear`).
    ToggleExcludePreset(u8),
    /// Toggles `pinned` so outside scrim clicks keep the modal open until explicit close.
    TogglePin,
    /// Clears the active search query string and restarts live search.
    ClearQuery,
    /// Steps backward to an older query from MRU search history.
    CycleHistoryPrev,
    /// Toggles the footer `Open results in new tab` checkbox.
    ToggleOpenInNewTab,
    /// Executes the footer `Open in Find Window` action (honoring `open_in_new_tab`).
    OpenInFindWindow,
}

impl FindModalAction {
    /// Encodes this modal action into a disjoint high-bit `u64` payload.
    #[must_use]
    pub(crate) const fn encode(self) -> u64 {
        let code = match self {
            Self::ScrimDismiss => 1,
            Self::ToggleFileMask => 2,
            Self::ToggleFileMaskMenu => 3,
            Self::ToggleFilterMenu => 4,
            Self::TogglePin => 5,
            Self::ClearQuery => 6,
            Self::CycleHistoryPrev => 7,
            Self::ToggleOpenInNewTab => 8,
            Self::OpenInFindWindow => 9,
            Self::SetFileMaskPreset(idx) => 0x100 | (idx as u64),
            Self::ToggleExcludePreset(idx) => 0x200 | (idx as u64),
        };
        MODAL_ACTION_TAG | code
    }

    /// Decodes a high-bit tagged modal action, returning `None` for normal interned location IDs.
    #[must_use]
    pub(crate) const fn decode(raw: u64) -> Option<Self> {
        if (raw & MODAL_ACTION_TAG) == 0 {
            return None;
        }
        let code = raw & !MODAL_ACTION_TAG;
        match code {
            1 => Some(Self::ScrimDismiss),
            2 => Some(Self::ToggleFileMask),
            3 => Some(Self::ToggleFileMaskMenu),
            4 => Some(Self::ToggleFilterMenu),
            5 => Some(Self::TogglePin),
            6 => Some(Self::ClearQuery),
            7 => Some(Self::CycleHistoryPrev),
            8 => Some(Self::ToggleOpenInNewTab),
            9 => Some(Self::OpenInFindWindow),
            v if (v & 0xFF00) == 0x0100 => Some(Self::SetFileMaskPreset((v & 0xFF) as u8)),
            v if (v & 0xFF00) == 0x0200 => Some(Self::ToggleExcludePreset((v & 0xFF) as u8)),
            _ => None,
        }
    }
}

/// Applies one modal-local control action against `WorkbenchState`.
pub(crate) fn apply_find_modal_action(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    action: FindModalAction,
) {
    use crate::search_panel::modal_state::SearchModalField;
    use crate::workbench_app::shell_state::{ActiveInput, PanelId};

    match action {
        FindModalAction::ScrimDismiss => {
            let modal = &mut state.shell.w6.search_view.modal;
            if modal.file_mask_menu_open || modal.filter_menu_open {
                modal.file_mask_menu_open = false;
                modal.filter_menu_open = false;
            } else if !modal.pinned {
                state.shell.w6.find_in_files_open = false;
            }
        }
        FindModalAction::ToggleFileMask => {
            let view = &mut state.shell.w6.search_view;
            view.modal.file_mask_menu_open = false;
            view.modal.filter_menu_open = false;
            if view.modal.file_mask_enabled {
                if !view.filters.include_spec.trim().is_empty() {
                    view.modal.saved_file_mask = view.filters.include_spec.clone();
                }
                view.filters.include_spec.clear();
                view.modal.include_input.sync_from_external("");
                view.modal.file_mask_enabled = false;
                if view.modal.focused_field == SearchModalField::Include {
                    view.modal.focused_field = SearchModalField::Query;
                    state.shell.active_input = ActiveInput::Search;
                }
            } else {
                view.modal.file_mask_enabled = true;
                if view.filters.include_spec.trim().is_empty()
                    && !view.modal.saved_file_mask.trim().is_empty()
                {
                    let restored = view.modal.saved_file_mask.clone();
                    view.filters.include_spec = restored.clone();
                    view.modal.include_input.sync_from_external(&restored);
                }
                view.modal.focused_field = SearchModalField::Include;
                state.shell.active_input = ActiveInput::SearchInclude;
            }
            crate::workbench_app::input::restart_search(state);
        }
        FindModalAction::ToggleFileMaskMenu => {
            let modal = &mut state.shell.w6.search_view.modal;
            modal.filter_menu_open = false;
            modal.file_mask_menu_open = !modal.file_mask_menu_open;
        }
        FindModalAction::SetFileMaskPreset(idx) => {
            if let Some(&preset) = FILE_MASK_PRESETS.get(idx as usize) {
                let view = &mut state.shell.w6.search_view;
                view.modal.file_mask_enabled = true;
                view.modal.file_mask_menu_open = false;
                view.modal.saved_file_mask = preset.to_owned();
                view.filters.include_spec = preset.to_owned();
                view.modal.include_input.sync_from_external(preset);
                view.modal.focused_field = SearchModalField::Include;
                state.shell.active_input = ActiveInput::SearchInclude;
                crate::workbench_app::input::restart_search(state);
            }
        }
        FindModalAction::ToggleFilterMenu => {
            let modal = &mut state.shell.w6.search_view.modal;
            modal.file_mask_menu_open = false;
            modal.filter_menu_open = !modal.filter_menu_open;
        }
        FindModalAction::ToggleExcludePreset(idx) => {
            let view = &mut state.shell.w6.search_view;
            match idx {
                0 => toggle_exclude_token(&mut view.filters.exclude_spec, "target/**"),
                1 => toggle_exclude_token(&mut view.filters.exclude_spec, "node_modules/**"),
                2 => view.filters.exclude_spec.clear(),
                _ => return,
            }
            let updated = view.filters.exclude_spec.clone();
            view.modal.exclude_input.sync_from_external(&updated);
            crate::workbench_app::input::restart_search(state);
        }
        FindModalAction::TogglePin => {
            state.shell.w6.search_view.modal.pinned = !state.shell.w6.search_view.modal.pinned;
        }
        FindModalAction::ClearQuery => {
            state.shell.search_query.clear();
            let modal = &mut state.shell.w6.search_view.modal;
            modal.query_input.sync_from_external("");
            modal.selected_index = 0;
            modal.scroll_offset = 0;
            modal.history.reset_cursor();
            modal.focused_field = SearchModalField::Query;
            state.shell.active_input = ActiveInput::Search;
            crate::workbench_app::input::restart_search(state);
        }
        FindModalAction::CycleHistoryPrev => {
            let next = state
                .shell
                .w6
                .search_view
                .modal
                .history
                .step_prev(&state.shell.search_query);
            if let Some(query) = next {
                state.shell.search_query = query;
                let modal = &mut state.shell.w6.search_view.modal;
                modal.query_input.sync_from_external(&state.shell.search_query);
                modal.selected_index = 0;
                modal.scroll_offset = 0;
                crate::workbench_app::input::restart_search(state);
            }
        }
        FindModalAction::ToggleOpenInNewTab => {
            state.shell.w6.search_view.modal.open_in_new_tab =
                !state.shell.w6.search_view.modal.open_in_new_tab;
        }
        FindModalAction::OpenInFindWindow => {
            if state.shell.w6.search_view.modal.open_in_new_tab {
                let query = state.shell.search_query.clone();
                if let Ok(mut c) = state.controller.try_borrow_mut()
                    && c.open_search_results_in_editor_tab(&query).is_ok()
                {
                    state.shell.w6.find_in_files_open = false;
                    state.shell.active_input = ActiveInput::Editor;
                }
            } else {
                state.shell.w6.find_in_files_open = false;
                state.shell.activate_panel(PanelId::Search);
                state.shell.active_input = ActiveInput::Search;
            }
        }
    }
}

/// Adds or removes one comma-separated glob pattern from an exclude specification string.
fn toggle_exclude_token(spec: &mut String, pattern: &str) {
    let mut tokens = kode_core::search::split_glob_patterns(spec);
    if let Some(pos) = tokens.iter().position(|t| t == pattern) {
        tokens.remove(pos);
    } else {
        tokens.push(pattern.to_owned());
    }
    *spec = tokens.join(", ");
}

#[cfg(test)]
mod tests {
    use super::{FILE_MASK_PRESETS, FindModalAction};

    #[test]
    fn modal_actions_round_trip_without_colliding_with_location_ids() {
        let cases = [
            FindModalAction::ScrimDismiss,
            FindModalAction::ToggleFileMask,
            FindModalAction::ToggleFileMaskMenu,
            FindModalAction::ToggleFilterMenu,
            FindModalAction::TogglePin,
            FindModalAction::ClearQuery,
            FindModalAction::CycleHistoryPrev,
            FindModalAction::ToggleOpenInNewTab,
            FindModalAction::OpenInFindWindow,
            FindModalAction::SetFileMaskPreset(0),
            FindModalAction::SetFileMaskPreset((FILE_MASK_PRESETS.len() - 1) as u8),
            FindModalAction::ToggleExcludePreset(0),
            FindModalAction::ToggleExcludePreset(2),
        ];
        for action in cases {
            assert_eq!(FindModalAction::decode(action.encode()), Some(action));
        }
        assert_eq!(FindModalAction::decode(0), None);
        assert_eq!(FindModalAction::decode(1), None);
        assert_eq!(FindModalAction::decode(100_000), None);
    }
}
