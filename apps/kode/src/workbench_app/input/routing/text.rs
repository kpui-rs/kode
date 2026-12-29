// @author kongweiguang
#![deny(unsafe_code)]

//! Text-input routing for overlays and active text sinks.

use super::{InputTarget, overlay, resolve_input_target, resolve_without_overlay};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use kpui::platform::PlatformEvent;

pub(super) fn handle_text_input(state: &mut WorkbenchState, text: &str, from_ime: bool) -> bool {
    if let Some(suppressed) = state.shell.suppress_ctrl_char.take()
        && super::super::filter::is_suppressed_chord_text(text, suppressed)
    {
        return true;
    }
    if super::super::filter::is_single_control_char(text) {
        return false;
    }
    if super::super::has_pending_close(state) {
        return false;
    }
    if state.shell.w6.git_log_refs_filter_focused {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if !filtered.is_empty() {
            state.shell.w6.git_log_refs_filter.push_str(&filtered);
        }
        return true;
    }
    let target = match resolve_input_target(state) {
        InputTarget::ImeComposition => resolve_without_overlay(state),
        other => other,
    };
    match target {
        InputTarget::Overlay(overlay) => overlay::route_overlay_text(state, overlay, text),
        InputTarget::Panel(PanelId::Project) => {
            if !state.shell.w6.explorer_filter_focused
                && super::super::explorer_view::try_handle_speed_search_text(state, text)
                    .unwrap_or(false)
            {
                return true;
            }
            overlay::route_explorer_filter_text(state, text, from_ime)
        }
        InputTarget::TextSink(_) | InputTarget::Panel(_) | InputTarget::GlobalShortcut => {
            route_text_sink_text(state, text, from_ime)
        }
        InputTarget::ImeComposition => false,
    }
}

/// Routes text to the active text sink after overlays have been excluded.
fn route_text_sink_text(state: &mut WorkbenchState, text: &str, from_ime: bool) -> bool {
    let event = PlatformEvent::TextInput {
        window: state.window_id,
        text: text.to_string(),
        from_ime,
    };
    if let Some(handled) =
        super::super::explorer_filter::try_handle_explorer_filter_event(state, &event)
    {
        return handled;
    }
    if let Some(handled) = super::super::dialog_events::handle_w8_text(state, text) {
        return handled;
    }
    if let Some(handled) = super::super::editor::handle_aux_text_input(state, text) {
        return handled;
    }
    let diff = super::super::diff_toolbar_active(state);
    state.shell.reconcile_active_input_with_diff(diff);
    let panel_vis = |p| state.shell.is_panel_effectively_visible(p, diff);
    match state.shell.active_input {
        ActiveInput::Terminal if panel_vis(PanelId::Terminal) => {
            super::super::pointer_terminal::handle_terminal_text_input(state, text)
        }
        ActiveInput::Search if panel_vis(PanelId::Search) => {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if filtered.is_empty() {
                return false;
            }
            state.shell.search_query.push_str(&filtered);
            super::super::filter::restart_search(state);
            true
        }
        ActiveInput::Commit if panel_vis(PanelId::Commit) => {
            let filtered = super::super::filter::normalize_multiline_text(text);
            if filtered.is_empty() {
                return false;
            }
            let _ = state.shell.commit_composer.push_text(&filtered, 0);
            state.shell.commit_message = state.shell.commit_composer.text().to_owned();
            state
                .amend_draft
                .mark_draft_edited(&state.shell.commit_message);
            true
        }
        ActiveInput::Editor if super::super::filter::editor_owns_input(state) => {
            let filtered = super::super::filter::normalize_multiline_text(text);
            if filtered.is_empty() {
                return false;
            }
            if let Some(handled) = super::super::vim::try_handle_vim_text(state, &filtered) {
                return handled;
            }
            super::super::editor::handle_editor_text_char(
                state,
                &filtered,
                state.ime_composing || from_ime,
            )
        }
        _ => false,
    }
}
