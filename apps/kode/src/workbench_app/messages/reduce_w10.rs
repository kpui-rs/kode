// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 10 state, messages, routes, and reducers for splitters, tooltips, stripe menu, and shortcuts.

use std::collections::BTreeMap;

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Point, Px, Route, ValueState};

use super::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::emit::editor::folding_minimap::FoldState;
use crate::workbench_app::emit::overlays::shortcuts_modal::ShortcutsModalState;
use crate::workbench_app::emit::overlays::stripe_menu::{
    StripeContextMenuState, StripeMenuAction, apply_stripe_menu_action,
};
use crate::workbench_app::emit::overlays::tooltip::TooltipTracker;
use crate::workbench_app::input::splitters::SplitterDragState;
use crate::workbench_app::layout_prefs::PersistedLayoutPrefs;
use crate::workbench_app::shell_state::PanelId;

/// Consolidated Wave 10 interactive UI state stored on `WorkbenchState`.
#[derive(Clone, Debug)]
pub(crate) struct W10State {
    pub(crate) layout_prefs: PersistedLayoutPrefs,
    pub(crate) layout_hydrated: bool,
    pub(crate) splitter_drag: SplitterDragState,
    pub(crate) tooltip: TooltipTracker,
    pub(crate) stripe_menu: StripeContextMenuState,
    pub(crate) shortcuts_modal: ShortcutsModalState,
    pub(crate) editor_folds: BTreeMap<String, FoldState>,
    pub(crate) chord_k_armed: bool,
}

impl Default for W10State {
    fn default() -> Self {
        Self {
            layout_prefs: PersistedLayoutPrefs::default(),
            layout_hydrated: false,
            splitter_drag: SplitterDragState::new(),
            tooltip: TooltipTracker::new(),
            stripe_menu: StripeContextMenuState::default(),
            shortcuts_modal: ShortcutsModalState::new(),
            editor_folds: BTreeMap::new(),
            chord_k_armed: false,
        }
    }
}

/// Typed Wave 10 messages multiplexed through `WorkbenchMsg::W10`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum W10Msg {
    OpenStripeMenu(u64),
    StripeMenuAction(u64),
    CloseStripeMenu,
    OpenShortcutsModal,
    CloseShortcutsModal,
    ToggleEditorFold(u64),
    MinimapJumpLine(u64),
    SelectKeymapPreset(u64),
    ResetKeymapOverrides,
}

/// Route handles registered for Wave 10 interactive chrome.
#[derive(Clone, Copy, Debug)]
pub(crate) struct W10Routes {
    pub(crate) open_stripe_menu: Route<u64>,
    pub(crate) stripe_menu_action: Route<u64>,
    pub(crate) close_stripe_menu: Route<u64>,
    pub(crate) open_shortcuts_modal: Route<u64>,
    pub(crate) close_shortcuts_modal: Route<u64>,
    pub(crate) toggle_editor_fold: Route<u64>,
    pub(crate) minimap_jump_line: Route<u64>,
    pub(crate) select_keymap_preset: Route<u64>,
    pub(crate) reset_keymap_overrides: Route<u64>,
}

/// Registers every Wave 10 route handle.
pub(super) fn register_w10_routes(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<W10Routes, RegisterError> {
    Ok(W10Routes {
        open_stripe_menu: setup.route(|r| WorkbenchMsg::W10(W10Msg::OpenStripeMenu(r)))?,
        stripe_menu_action: setup.route(|r| WorkbenchMsg::W10(W10Msg::StripeMenuAction(r)))?,
        close_stripe_menu: setup.route(|_| WorkbenchMsg::W10(W10Msg::CloseStripeMenu))?,
        open_shortcuts_modal: setup.route(|_| WorkbenchMsg::W10(W10Msg::OpenShortcutsModal))?,
        close_shortcuts_modal: setup.route(|_| WorkbenchMsg::W10(W10Msg::CloseShortcutsModal))?,
        toggle_editor_fold: setup.route(|r| WorkbenchMsg::W10(W10Msg::ToggleEditorFold(r)))?,
        minimap_jump_line: setup.route(|r| WorkbenchMsg::W10(W10Msg::MinimapJumpLine(r)))?,
        select_keymap_preset: setup.route(|r| WorkbenchMsg::W10(W10Msg::SelectKeymapPreset(r)))?,
        reset_keymap_overrides: setup.route(|_| WorkbenchMsg::W10(W10Msg::ResetKeymapOverrides))?,
    })
}

/// Hydrates persisted splitter dimensions once from the validated `settings.jsonc` buffer.
pub(crate) fn hydrate_layout_prefs(state: &mut WorkbenchState) {
    if state.w10.layout_hydrated {
        return;
    }
    state.w10.layout_hydrated = true;
    state.w10.layout_prefs = PersistedLayoutPrefs::from_settings_state(&state.shell.settings);
}

/// Handles Wave 10 messages (and closes Wave 10 overlays on `CloseOverlays`).
pub(super) fn try_reduce_w10(
    state: &mut WorkbenchState,
    message: WorkbenchMsg,
) -> Result<Option<WorkbenchMsg>, String> {
    hydrate_layout_prefs(state);
    if message == WorkbenchMsg::CloseOverlays {
        state.w10.stripe_menu.close();
        state.w10.shortcuts_modal.close();
        state.w10.tooltip.dismiss();
        super::terminal_g1::close_menu(state);
        return Ok(Some(message));
    }
    if let WorkbenchMsg::TerminalG1Action(raw) = message {
        super::terminal_g1::reduce_terminal_g1(state, raw)?;
        return Ok(None);
    }
    let WorkbenchMsg::W10(msg) = message else {
        return Ok(Some(message));
    };
    reduce_w10(state, msg)?;
    Ok(None)
}

fn reduce_w10(state: &mut WorkbenchState, msg: W10Msg) -> Result<(), String> {
    match msg {
        W10Msg::OpenStripeMenu(raw_panel) => {
            if let Some(panel) = PanelId::from_raw(raw_panel) {
                let anchor = state
                    .shell
                    .w6
                    .last_pointer_pos
                    .unwrap_or_else(|| Point::new(Px(44.0), Px(80.0)));
                state.shell.close_popup();
                state.w10.tooltip.dismiss();
                state.w10.stripe_menu.open_at(panel, anchor);
            }
        }
        W10Msg::StripeMenuAction(raw) => {
            let target = state.w10.stripe_menu.panel;
            state.w10.stripe_menu.close();
            if let Some(action) = StripeMenuAction::from_raw(raw) {
                apply_stripe_menu_action(&mut state.shell, target, action);
            }
        }
        W10Msg::CloseStripeMenu => state.w10.stripe_menu.close(),
        W10Msg::OpenShortcutsModal => {
            state.shell.close_popup();
            state.shell.settings_open = false;
            state.w10.stripe_menu.close();
            state.w10.tooltip.dismiss();
            state.w10.shortcuts_modal.open();
        }
        W10Msg::CloseShortcutsModal => state.w10.shortcuts_modal.close(),
        W10Msg::ToggleEditorFold(packed) => {
            let active_path = state
                .controller
                .try_borrow()
                .ok()
                .and_then(|c| c.active_display_path())
                .unwrap_or_default();
            if !active_path.is_empty() {
                if state.w10.editor_folds.len() >= 64
                    && !state.w10.editor_folds.contains_key(&active_path)
                    && let Some(oldest) = state.w10.editor_folds.keys().next().cloned()
                {
                    state.w10.editor_folds.remove(&oldest);
                }
                let start = (packed >> 32) as usize;
                let end = (packed & 0xFFFF_FFFF) as usize;
                let entry = state.w10.editor_folds.entry(active_path).or_default();
                if start == 0 {
                    entry.toggle_range(packed as usize, 0);
                } else {
                    entry.toggle_range(start, end);
                }
            }
        }
        W10Msg::MinimapJumpLine(line_1based) => {
            let mut next_scroll = state.shell.editor_scroll_line;
            super::reduce::with_controller(state, |c| {
                c.jump_to_line_col(line_1based.saturating_sub(1), 0);
                next_scroll = c.active_view_state().scroll_line;
                Ok(())
            })?;
            state.shell.editor_scroll_line = next_scroll;
        }
        W10Msg::SelectKeymapPreset(idx) => {
            use crate::workbench_app::picker::KeymapPreset;
            if let Some(preset) = KeymapPreset::ALL.get(idx as usize).copied() {
                state.shell.w6.keymap_preset = preset;
            }
        }
        W10Msg::ResetKeymapOverrides => {
            state.shell.w6.keymap_preset =
                crate::workbench_app::picker::KeymapPreset::IntelliJIdea;
            state.shell.w6.keymap_override_count = 0;
        }
    }
    Ok(())
}
