// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 10 state, messages, routes, and reducers for splitters, tooltips, stripe menu, and shortcuts.

use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Point, Route, ValueState};

use super::{WorkbenchMsg, WorkbenchState};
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
            chord_k_armed: false,
        }
    }
}

impl W10State {
    /// Initializes Wave 10 state with persisted layout preferences hydrated from user settings.
    pub(crate) fn from_settings(settings: &crate::workbench_app::shell_state::SettingsState) -> Self {
        Self {
            layout_prefs: PersistedLayoutPrefs::from_settings_state(settings),
            layout_hydrated: true,
            ..Self::default()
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
    JumpToLineTop(u64),
    SelectKeymapPreset(u64),
    ResetKeymapOverrides,
    OpenKeyRecorder(u64),
    ConfirmKeyRecorder,
    CancelKeyRecorder,
    RebaseSelectRow(u64),
    RebaseCycleAction(u64),
    RebaseMoveUp(u64),
    RebaseMoveDown(u64),
    RebaseConfirm(u64),
    GutterPopupOp(u64),
    NodeWheel(u64),
    SplitterPointerDown(u64),
    SplitterPointerMove(u64),
    SplitterPointerUp(u64),
    #[cfg(test)]
    OpenFindCard,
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
    pub(crate) jump_to_line_top: Route<u64>,
    pub(crate) select_keymap_preset: Route<u64>,
    pub(crate) reset_keymap_overrides: Route<u64>,
    pub(crate) open_key_recorder: Route<u64>,
    pub(crate) confirm_key_recorder: Route<u64>,
    pub(crate) cancel_key_recorder: Route<u64>,
    pub(crate) rebase_select_row: Route<u64>,
    pub(crate) rebase_cycle_action: Route<u64>,
    pub(crate) rebase_move_up: Route<u64>,
    pub(crate) rebase_move_down: Route<u64>,
    pub(crate) rebase_confirm: Route<u64>,
    pub(crate) gutter_popup_op: Route<u64>,
    pub(crate) node_wheel: Route<u64>,
    pub(crate) splitter_pointer_down: Route<u64>,
    pub(crate) splitter_pointer_move: Route<u64>,
    pub(crate) splitter_pointer_up: Route<u64>,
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
        jump_to_line_top: setup.route(|r| WorkbenchMsg::W10(W10Msg::JumpToLineTop(r)))?,
        select_keymap_preset: setup.route(|r| WorkbenchMsg::W10(W10Msg::SelectKeymapPreset(r)))?,
        reset_keymap_overrides: setup.route(|_| WorkbenchMsg::W10(W10Msg::ResetKeymapOverrides))?,
        open_key_recorder: setup.route(|r| WorkbenchMsg::W10(W10Msg::OpenKeyRecorder(r)))?,
        confirm_key_recorder: setup.route(|_| WorkbenchMsg::W10(W10Msg::ConfirmKeyRecorder))?,
        cancel_key_recorder: setup.route(|_| WorkbenchMsg::W10(W10Msg::CancelKeyRecorder))?,
        rebase_select_row: setup.route(|r| WorkbenchMsg::W10(W10Msg::RebaseSelectRow(r)))?,
        rebase_cycle_action: setup.route(|r| WorkbenchMsg::W10(W10Msg::RebaseCycleAction(r)))?,
        rebase_move_up: setup.route(|r| WorkbenchMsg::W10(W10Msg::RebaseMoveUp(r)))?,
        rebase_move_down: setup.route(|r| WorkbenchMsg::W10(W10Msg::RebaseMoveDown(r)))?,
        rebase_confirm: setup.route(|r| WorkbenchMsg::W10(W10Msg::RebaseConfirm(r)))?,
        gutter_popup_op: setup.route(|r| WorkbenchMsg::W10(W10Msg::GutterPopupOp(r)))?,
        node_wheel: setup.route(|r| WorkbenchMsg::W10(W10Msg::NodeWheel(r)))?,
        splitter_pointer_down: setup.route(|r| WorkbenchMsg::W10(W10Msg::SplitterPointerDown(r)))?,
        splitter_pointer_move: setup.route(|r| WorkbenchMsg::W10(W10Msg::SplitterPointerMove(r)))?,
        splitter_pointer_up: setup.route(|r| WorkbenchMsg::W10(W10Msg::SplitterPointerUp(r)))?,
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
        state.shell.w6.gutter_popup_hunk = None;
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
    chrome_layout(state, msg)?;
    Ok(None)
}

#[cfg(test)]
pub(crate) fn reduce_w10_for_test(state: &mut WorkbenchState, msg: W10Msg) -> Result<(), String> {
    chrome_layout(state, msg)
}

fn chrome_layout(state: &mut WorkbenchState, msg: W10Msg) -> Result<(), String> {
    match msg {
        W10Msg::OpenStripeMenu(raw_panel) => {
            if let Some(panel) = PanelId::from_raw(raw_panel) {
                let anchor = state
                    .shell
                    .w6
                    .last_pointer_pos
                    .unwrap_or_else(|| {
                        Point::new(
                            crate::workbench_app::chrome::tokens::STRIPE_MENU_FALLBACK_X,
                            crate::workbench_app::chrome::tokens::STRIPE_MENU_FALLBACK_Y,
                        )
                    });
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
            super::settings_h3::settings_draft::close_if_open(state);
            state.w10.stripe_menu.close();
            state.w10.tooltip.dismiss();
            state.w10.shortcuts_modal.open();
        }
        W10Msg::CloseShortcutsModal => state.w10.shortcuts_modal.close(),
        W10Msg::ToggleEditorFold(packed) => toggle_editor_fold(state, packed),
        W10Msg::JumpToLineTop(line) => {
            super::search_quick_open::record_current_nav_origin(state);
            state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
            let mut next_scroll = state.shell.editor_scroll_line;
            super::reduce::with_controller(state, |c| {
                c.jump_to_line_col_top(line.saturating_sub(1), 0);
                next_scroll = c.active_view_state().scroll_line;
                Ok(())
            })?;
            state.shell.editor_scroll_line = next_scroll;
            super::search_quick_open::record_post_nav_location(state);
        }
        W10Msg::SelectKeymapPreset(_)
        | W10Msg::ResetKeymapOverrides
        | W10Msg::OpenKeyRecorder(_)
        | W10Msg::ConfirmKeyRecorder
        | W10Msg::CancelKeyRecorder => reduce_keymap_msg(state, msg),
        W10Msg::RebaseSelectRow(r) | W10Msg::RebaseCycleAction(r) | W10Msg::RebaseMoveUp(r) | W10Msg::RebaseMoveDown(r) | W10Msg::RebaseConfirm(r) | W10Msg::GutterPopupOp(r) => {
            reduce_rebase_msg(state, msg, r);
        }
        // Raw wheel and splitter capture gestures are applied via committed EventCtx bounds in `pointer_bridge`.
        W10Msg::NodeWheel(_)
        | W10Msg::SplitterPointerDown(_)
        | W10Msg::SplitterPointerMove(_)
        | W10Msg::SplitterPointerUp(_) => {}
        #[cfg(test)]
        W10Msg::OpenFindCard => {
            let mut find = std::mem::take(&mut state.shell.w6.find_replace);
            find.open_find();
            find.sync_to_w6(state);
            state.shell.w6.find_replace = find;
            state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::EditorFind;
        }
    }
    Ok(())
}

/// Handles Wave 10 keymap preset switching, reset, and inline chord recorder actions.
fn reduce_keymap_msg(state: &mut WorkbenchState, msg: W10Msg) {
    if super::settings_h3::settings_draft::keymap::reduce(state, msg) { return; }
    match msg {
        W10Msg::SelectKeymapPreset(idx) => {
            use crate::workbench_app::picker::KeymapPreset;
            if let Some(preset) = KeymapPreset::ALL.get(idx as usize).copied() {
                state.shell.w6.keymap_preset = preset;
                let lit = format!("\"{}\"", preset.id());
                let _ = state.shell.settings.apply_jsonc_update("keyboard.preset", &lit);
                state.shell.w6.quick_open.set_keymap_preset(preset);
            }
        }
        W10Msg::ResetKeymapOverrides => {
            let default_preset = crate::workbench_app::picker::KeymapPreset::IntelliJIdea;
            state.shell.w6.keymap_preset = default_preset;
            state.shell.w6.keymap_overrides.clear();
            state.shell.w6.keymap_override_count = 0;
            state.shell.w6.quick_open.keymap_overrides.clear();
            state.shell.w6.quick_open.set_keymap_preset(default_preset);
        }
        W10Msg::OpenKeyRecorder(idx) => {
            use crate::workbench_app::emit::overlays::keymap_settings::RECORDABLE_SHORTCUT_IDS;
            if let Some(&cmd_id) = RECORDABLE_SHORTCUT_IDS.get(idx as usize) {
                let current = crate::workbench_app::quick_open::commands_catalog::preset_shortcut_for_command(
                    state.shell.w6.keymap_preset,
                    cmd_id,
                );
                state.shell.w6.floating_picker.open_inline_recorder(cmd_id.to_owned(), current);
            }
        }
        W10Msg::ConfirmKeyRecorder => confirm_key_recorder(state),
        W10Msg::CancelKeyRecorder => state.shell.w6.floating_picker.recorder.cancel(),
        _ => {}
    }
}

/// Copies the active keymap preset and user overrides into `quick_open` state.
pub(crate) fn sync_quick_open_keymap(state: &mut WorkbenchState) {
    let w6 = &mut state.shell.w6;
    w6.quick_open.keymap_preset = w6.keymap_preset;
    w6.quick_open.keymap_overrides = w6
        .keymap_overrides
        .iter()
        .map(|b| (b.action_id.clone(), b.chord.clone()))
        .collect();
}

/// Commits the active `KeyChordRecorder` binding into user overrides and refreshes palette badges.
pub(crate) fn confirm_key_recorder(state: &mut WorkbenchState) {
    if super::settings_h3::settings_draft::keymap::confirm(state) { return; }
    let Some(binding) = state.shell.w6.floating_picker.recorder.confirm("") else {
        return;
    };
    let action_id = binding.action_id.clone();
    let chord = binding.chord.clone();
    if let Some(slot) = state
        .shell
        .w6
        .keymap_overrides
        .iter_mut()
        .find(|b| b.action_id == action_id)
    {
        *slot = binding;
    } else {
        state.shell.w6.keymap_overrides.push(binding);
    }
    state.shell.w6.keymap_override_count = state.shell.w6.keymap_overrides.len();
    sync_quick_open_keymap(state);
    if state.shell.w6.quick_open.open {
        state.shell.w6.quick_open.refresh_results();
    }
    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
        "settings-keymap-recorded",
        &[
            ("id", kode_core::i18n::ArgValue::Str(&action_id)),
            ("chord", kode_core::i18n::ArgValue::Str(&chord)),
        ],
    ));
}

/// Toggles one editor fold range through the shared controller fold command (`single source`).
fn toggle_editor_fold(state: &mut WorkbenchState, packed: u64) {
    let (start, _end) = ((packed >> 32) as usize, (packed & 0xFFFF_FFFF) as usize); // TOKEN-ALLOW: 32-bit packed range mask
    // `start` is a 1-based document line packed by emission; map to the 0-based fold anchor.
    let anchor = if start == 0 { packed } else { start.saturating_sub(1) as u64 };
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.apply_fold_command(
            crate::workbench_app::controller::fold_layout::FoldCommand::Toggle { anchor },
        );
    }
}

/// Applies Interactive Rebase row selection, action cycling, reordering, and confirmation.
fn reduce_rebase_msg(state: &mut WorkbenchState, msg: W10Msg, row: u64) {
    use kode_git::RebaseAction;
    match msg {
        W10Msg::RebaseSelectRow(_) => {
            if let Some(dialog) = state.shell.w6.rebase_dialog.as_mut()
                && (row as usize) < dialog.plan.items.len()
            {
                dialog.selected_row = row as usize;
            }
        }
        W10Msg::RebaseCycleAction(_) => {
            if let Some(dialog) = state.shell.w6.rebase_dialog.as_mut()
                && let Some(item) = dialog.plan.items.get(row as usize)
            {
                let next = match item.action {
                    RebaseAction::Pick => RebaseAction::Reword,
                    RebaseAction::Reword => RebaseAction::Edit,
                    RebaseAction::Edit => RebaseAction::Squash,
                    RebaseAction::Squash => RebaseAction::Fixup,
                    RebaseAction::Fixup => RebaseAction::Drop,
                    RebaseAction::Drop => RebaseAction::Pick,
                };
                dialog.selected_row = row as usize;
                dialog.plan.set_action(row as usize, next);
                dialog.revalidate();
            }
        }
        W10Msg::RebaseMoveUp(_) | W10Msg::RebaseMoveDown(_) => {
            if let Some(dialog) = state.shell.w6.rebase_dialog.as_mut() {
                dialog.selected_row = row as usize;
                let delta = if matches!(msg, W10Msg::RebaseMoveUp(_)) { -1 } else { 1 };
                let _ = dialog.handle_move_key(delta);
            }
        }
        W10Msg::RebaseConfirm(_) => {
            if let Some(dialog) = state.shell.w6.rebase_dialog.take() {
                if let Err(err) = dialog.plan.validate() {
                    let mut restored = dialog;
                    restored.validation_error = Some(err.to_string());
                    state.shell.w6.rebase_dialog = Some(restored);
                } else {
                    let count = dialog.plan.items.len();
                    state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
                        "git-rebase-plan-validated",
                        &[("count", kode_core::i18n::ArgValue::Int(count as i64))],
                    ));
                }
            }
        }
        W10Msg::GutterPopupOp(op) => {
            reduce_gutter_popup_op(state, op);
        }
        _ => {}
    }
}

pub(crate) fn reduce_gutter_popup_op(state: &mut WorkbenchState, op: u64) {
    if crate::workbench_app::emit::overlays::gutter_menu::try_reduce_gutter_menu_op(state, op) {
        return;
    }
    let hunk_count = state.shell.w6.git_gutter.as_ref().map_or(0, |s| s.hunks().len());
    match op {
        0 if hunk_count > 0 => {
            let cur = state.shell.w6.gutter_popup_hunk.unwrap_or(0);
            state.shell.w6.gutter_popup_hunk = Some((cur + hunk_count - 1) % hunk_count);
        }
        1 if hunk_count > 0 => {
            let cur = state.shell.w6.gutter_popup_hunk.unwrap_or(0);
            state.shell.w6.gutter_popup_hunk = Some((cur + 1) % hunk_count);
        }
        2 => crate::workbench_app::emit::editor::gutter_diff_popup::rollback_active_gutter_hunk(state),
        3 => {
            let next = !state.shell.w6.blame_visible;
            crate::workbench_app::emit::editor::gutter_diff::set_blame_visible(state, next);
        }
        4 => stage_active_gutter_hunk(state),
        5 => state.shell.w6.gutter_popup_hunk = None,
        6 => crate::workbench_app::emit::editor::gutter_diff_popup::copy_active_gutter_old_text(state),
        7 => crate::workbench_app::emit::editor::gutter_diff_popup::open_active_gutter_hunk_diff(state),
        open_idx if open_idx >= 1000 && hunk_count > 0 => {
            let target_idx = ((open_idx - 1000) as usize).min(hunk_count - 1);
            state.shell.w6.gutter_popup_hunk = if state.shell.w6.gutter_popup_hunk == Some(target_idx) {
                None
            } else {
                Some(target_idx)
            };
        }
        _ => {}
    }
}

/// Stages only the currently selected gutter hunk into the Git index without touching sibling hunks.
fn stage_active_gutter_hunk(state: &mut WorkbenchState) {
    use crate::workbench_app::emit::editor::gutter_diff_popup::push_gutter_hunk_toast;
    use crate::workbench_app::services::notifications::ToastSeverity;
    let target = state.shell.w6.gutter_popup_hunk.and_then(|idx| {
        let hunk = state.shell.w6.git_gutter.as_ref()?.hunks().get(idx)?;
        Some((idx, hunk.removed_lines.clone(), hunk.added_lines.clone()))
    });
    state.shell.w6.gutter_popup_hunk = None;
    let Some((hunk_idx, removed, added)) = target else { return; };
    let info = state.controller.try_borrow().ok().and_then(|c| {
        let rel = c.active_display_path()?;
        Some((std::path::PathBuf::from(c.workspace_root_str()), rel))
    });
    let Some((root, rel)) = info else { return; };
    let res = kode_git::GitCliRepo::open(&root)
        .map_err(|e| e.to_string())
        .and_then(|repo| {
            kode_git::stage_single_hunk(&repo, &rel, hunk_idx, &removed, &added)
                .map_err(|e| e.to_string())
        });
    match res {
        Ok(()) => {
            if let Ok(mut c) = state.controller.try_borrow_mut() { c.refresh_git_state(); }
            let _ = crate::workbench_app::emit::editor::gutter_diff::recompute_active_gutter(state);
            let msg = crate::workbench_app::i18n::tr_args(
                "git-diff-hunk-staged",
                &[("path", kode_core::i18n::ArgValue::Str(&rel))],
            );
            push_gutter_hunk_toast(state, ToastSeverity::Success, &msg);
        }
        Err(err) => push_gutter_hunk_toast(state, ToastSeverity::Error, &err),
    }
}
