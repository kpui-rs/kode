// @author kongweiguang
#![deny(unsafe_code)]

//! Single keyboard/text routing entry with strict priority:
//! IME composition -> topmost popup/modal -> active text input -> focused panel -> global shortcuts.

use kpui::platform::PlatformEvent;

mod escape;
mod overlay;
mod pointer;
mod text;
pub(crate) use self::escape::handle_escape;
pub(crate) use pointer::focus_find_bar_from_pointer;
#[cfg(test)]
pub(crate) use pointer::focus_inline_replace;

use super::focus;
use super::overlay_dispatch::{TopmostOverlay, resolve_topmost};
use super::{
    MOD_ALT, MOD_CONTROL, MOD_META, MOD_SHIFT, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
    VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

/// Single resolved keyboard target for the live workbench state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputTarget {
    ImeComposition,
    Overlay(TopmostOverlay),
    TextSink(ActiveInput),
    Panel(PanelId),
    GlobalShortcut,
}

/// Resolves the one authoritative target that owns the next keyboard event.
#[allow(clippy::too_many_lines, reason = "Flat priority table mirrored by tests")]
pub(crate) fn resolve_input_target(state: &WorkbenchState) -> InputTarget {
    if state.ime_composing {
        return InputTarget::ImeComposition;
    }
    if let Some(overlay) = resolve_topmost(state) {
        return InputTarget::Overlay(overlay);
    }
    resolve_without_overlay(state)
}

/// Resolves the target beneath overlays and transient IME composition.
pub(super) fn resolve_without_overlay(state: &WorkbenchState) -> InputTarget {
    if state.shell.w6.explorer_filter_focused && state.shell.is_active(PanelId::Project) {
        return InputTarget::Panel(PanelId::Project);
    }
    if state.shell.w6.explorer_tree_focused && state.shell.active_input == ActiveInput::Editor {
        return InputTarget::Panel(PanelId::Project);
    }
    if state.shell.active_input != ActiveInput::Editor {
        return InputTarget::TextSink(state.shell.active_input);
    }
    if let Some(panel) = focus::focused_shell_panel(&state.shell)
        && (panel != PanelId::Project || !state.shell.w6.explorer_tree_focused)
    {
        return InputTarget::Panel(panel);
    }
    if state.shell.w6.explorer_tree_focused {
        return InputTarget::Panel(PanelId::Project);
    }
    if super::filter::editor_owns_input(state) {
        InputTarget::TextSink(ActiveInput::Editor)
    } else {
        InputTarget::GlobalShortcut
    }
}

/// Returns whether an overlay is passive LSP chrome that lets non-Esc keys fall through.
pub(super) const fn is_passive_lsp(overlay: TopmostOverlay) -> bool {
    matches!(
        overlay,
        TopmostOverlay::LspWorkspaceSymbols
            | TopmostOverlay::LspCodeActions
            | TopmostOverlay::LspPeek
            | TopmostOverlay::LspCompletion
            | TopmostOverlay::LspSignature
            | TopmostOverlay::LspHover
    )
}

/// Dispatches one keyboard/text platform event through the unified router.
pub(crate) fn handle_platform_input(state: &mut WorkbenchState, event: &PlatformEvent) -> bool {
    let was_open = focus::shell_overlay_open(&state.shell);
    let pre_origin = (!was_open).then(|| focus::capture_shell_focus(&state.shell));
    let handled = match event {
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            modifiers,
            ..
        } => handle_key_down(state, *virtual_key, *modifiers),
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: false,
            modifiers,
            ..
        } => handle_key_up(state, *virtual_key, *modifiers),
        PlatformEvent::TextInput { text, from_ime, .. } => text::handle_text_input(state, text, *from_ime),
        _ => false,
    };
    let now_open = focus::shell_overlay_open(&state.shell);
    if !was_open
        && now_open
        && let Some(origin) = pre_origin
    {
        state.shell.focus_origin = Some(origin);
        state.shell.focus_overlay_open = true;
    }
    focus::reconcile_state_focus(state);
    handled
}

/// Handles key-up for double-shift detection, MRU commit, and Alt branch state.
fn handle_key_up(state: &mut WorkbenchState, virtual_key: u32, modifiers: u16) -> bool {
    text::update_held_mods(state, virtual_key, false);
    let ds = super::esc_double_shift::handle_shift_key_event(state, virtual_key, false, super::esc_double_shift::event_now_ms());
    let alt_changed = super::branch::sync_branch_alt_state(state, virtual_key, false, modifiers, MOD_ALT);
    ds || super::tabs::handle_tab_key_up(state, virtual_key).unwrap_or(false) || alt_changed
}

/// Handles one key-down event through exactly one priority-resolved handler.
fn handle_key_down(state: &mut WorkbenchState, virtual_key: u32, modifiers: u16) -> bool {
    state.shell.suppress_ctrl_char = None;
    text::update_held_mods(state, virtual_key, true);
    let modifiers = modifiers | state.shell.held_mods;
    let exact = modifiers & (MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_META);
    let _ = super::esc_double_shift::handle_shift_key_event(
        state,
        virtual_key,
        true,
        super::esc_double_shift::event_now_ms(),
    );
    let alt_changed =
        super::branch::sync_branch_alt_state(state, virtual_key, true, modifiers, MOD_ALT);
    if state.ime_composing && super::ime::ime_should_consume_key(state, virtual_key, modifiers) {
        return false;
    }
    if let Some(handled) = super::git_log_keys::handle_git_log_modal_key(state, virtual_key) { return handled; }
    if let Some(handled) = super::overlay_dispatch::handle_git_log_tag_prompt_key(state, virtual_key) { return handled; }
    if state.shell.w6.git_log_refs_filter_focused
        && !matches!(resolve_input_target(state), InputTarget::Overlay(_))
    {
        return route_git_refs_filter_key(state, virtual_key);
    }
    if state.shell.breadcrumb_dropdown.open
        && crate::workbench_app::emit::overlays::breadcrumb_popup::handle_breadcrumb_popup_key(
            state,
            virtual_key,
        )
    {
        return true;
    }
    if virtual_key == VK_ESCAPE {
        // IME owns Esc while composing; terminal apps always receive Esc directly.
        if state.ime_composing {
            return false;
        }
        if matches!(
            resolve_input_target(state),
            InputTarget::TextSink(ActiveInput::Terminal)
        ) && super::terminal_owns_input(state)
        {
            return route_terminal_key(state, virtual_key, exact);
        }
        return handle_escape(state);
    }
    let target = resolve_input_target(state);
    let handled = match target {
        InputTarget::ImeComposition => route_without_overlay(state, virtual_key, exact, modifiers),
        InputTarget::Overlay(overlay) => {
            overlay::route_overlay_key(state, overlay, virtual_key, modifiers)
        }
        InputTarget::TextSink(input) => {
            route_text_sink_key(state, input, virtual_key, exact, modifiers)
        }
        InputTarget::Panel(panel) => route_panel_key(state, panel, virtual_key, exact, modifiers),
        InputTarget::GlobalShortcut => route_global_key(state, virtual_key, exact, modifiers),
    };
    text::arm_chord_suppression(state, virtual_key, exact, handled);
    handled || alt_changed
}

/// Routes a key for a passive IME/lower layer without re-entering resolution.
pub(super) fn route_without_overlay(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
    modifiers: u16,
) -> bool {
    match resolve_without_overlay(state) {
        InputTarget::TextSink(input) => {
            route_text_sink_key(state, input, virtual_key, exact, modifiers)
        }
        InputTarget::Panel(panel) => route_panel_key(state, panel, virtual_key, exact, modifiers),
        _ => route_global_key(state, virtual_key, exact, modifiers),
    }
}

/// Routes a key while an overlay owns the input target.
fn route_text_sink_key(
    state: &mut WorkbenchState,
    input: ActiveInput,
    virtual_key: u32,
    exact: u16,
    modifiers: u16,
) -> bool {
    match input {
        ActiveInput::Terminal => {
            if super::terminal_owns_input(state) {
                if let Some(handled) =
                    super::pointer_terminal::handle_terminal_chord(state, virtual_key, exact)
                    && handled
                {
                    return true;
                }
                if super::terminal_owns_input(state)
                    && route_terminal_key(state, virtual_key, exact)
                {
                    return true;
                }
            }
            route_global_key(state, virtual_key, exact, modifiers)
        }
        ActiveInput::EditorFind => route_find_bar_key(state, virtual_key, exact) || route_global_key(state, virtual_key, exact, modifiers),
        ActiveInput::GitLogFilter => super::editor::handle_git_log_filter_key(state, virtual_key) || route_global_key(state, virtual_key, exact, modifiers),
        ActiveInput::Editor => route_editor_key(state, virtual_key, exact, modifiers),
        ActiveInput::Search
        | ActiveInput::Commit
        | ActiveInput::SearchInclude
        | ActiveInput::SearchExclude
        | ActiveInput::SearchReplace => {
            if input == ActiveInput::Commit && let Some(h) = text::handle_commit_key(state, virtual_key, exact) { return h; }
            if input == ActiveInput::Commit && exact == MOD_CONTROL && virtual_key == 0x44 && let Some(h) = crate::workbench_app::emit::project::commit::tree::nav::try_handle_commit_panel_vk(state, virtual_key, exact) { return h; }
            if let Some(h) = super::dialog_events::search_modal::handle_search_dock_key(state, virtual_key, modifiers) { return h; }
            if virtual_key == VK_BACK { return super::handle_backspace(state); }
            if virtual_key == VK_RETURN { return super::handle_enter(state); }
            route_global_key(state, virtual_key, exact, modifiers)
        }
        ActiveInput::BranchFilter | ActiveInput::NewBranch => {
            if super::branch::handle_branch_popup_key(state, virtual_key) {
                return true;
            }
            route_global_key(state, virtual_key, exact, modifiers)
        }
    }
}

/// Routes a key for a focused non-text panel, falling through to globals when unhandled.
fn route_panel_key(
    state: &mut WorkbenchState,
    panel: PanelId,
    virtual_key: u32,
    exact: u16,
    modifiers: u16,
) -> bool {
    if panel == PanelId::Project {
        let event = PlatformEvent::KeyInput {
            window: state.window_id,
            virtual_key,
            pressed: true,
            modifiers,
        };
        if let Some(handled) =
            super::explorer_filter::try_handle_explorer_filter_event(state, &event)
        {
            return handled;
        }
        if let Some(handled) = super::explorer_view::handle_key(state, virtual_key, exact) {
            return handled;
        }
    }
    if panel == PanelId::Git && let Some(h) = super::git_log_keys::handle_git_log_panel_key(state, virtual_key, exact) { return h; }
    if panel == PanelId::Git && virtual_key == VK_TAB && (exact & (MOD_CONTROL | MOD_ALT | MOD_META)) == 0 { return super::editor::toggle_git_details_tab(state); }
    if panel == PanelId::Commit && let Some(h) = crate::workbench_app::emit::project::commit::tree::nav::try_handle_commit_panel_vk(state, virtual_key, exact) { return h; }
    if virtual_key == VK_BACK {
        return super::handle_backspace(state);
    }
    if virtual_key == VK_RETURN {
        return super::handle_enter(state);
    }
    route_global_key(state, virtual_key, exact, modifiers)
}

/// Routes editor-owned keys: LSP, Vim, editor chords, then unmodified editing keys.
fn route_editor_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
    modifiers: u16,
) -> bool {
    if super::filter::editor_owns_input(state)
        && let Some(handled) =
            super::diff_lsp_events::route_editor_lsp_key(state, virtual_key, exact)
    {
        return handled;
    }
    if let Some(handled) = super::vim::try_handle_vim_key(state, virtual_key, exact) {
        return handled;
    }
    if super::filter::editor_owns_input(state)
        && let Some(handled) = super::editor::handle_editor_key(state, virtual_key, exact)
    {
        return handled;
    }
    if super::filter::editor_owns_input(state) && virtual_key == VK_BACK {
        return super::editor::handle_editor_backspace(state);
    }
    if super::filter::editor_owns_input(state) && virtual_key == VK_RETURN {
        return super::editor::handle_editor_enter(state);
    }
    if super::filter::editor_owns_input(state)
        && virtual_key == VK_TAB
        && (exact & (MOD_CONTROL | MOD_ALT | MOD_META)) == 0
    {
        // Tab indents (or inserts aligned indent); Shift+Tab always outdents covered lines.
        // Ctrl+Tab falls through to the tab MRU switcher.
        return super::handle_tab(state, (exact & MOD_SHIFT) != 0);
    }
    if super::filter::editor_owns_input(state)
        && exact == 0
        && let Some(handled) = route_editor_navigation_key(state, virtual_key)
    {
        return handled;
    }
    route_global_key(state, virtual_key, exact, modifiers)
}

/// Routes unmodified cursor navigation and page keys honoring multi-cursor and word wrap.
fn route_editor_navigation_key(state: &mut WorkbenchState, virtual_key: u32) -> Option<bool> {
    let page_step = state
        .controller
        .try_borrow()
        .ok()
        .map_or(24_i64, |c| c.visible_lines_count().max(1) as i64);
    match virtual_key {
        VK_UP => Some(super::editor::handle_editor_nav(state, -1, 0, false)),
        VK_DOWN => Some(super::editor::handle_editor_nav(state, 1, 0, false)),
        VK_LEFT => Some(super::editor::handle_editor_nav(state, 0, -1, false)),
        VK_RIGHT => Some(super::editor::handle_editor_nav(state, 0, 1, false)),
        VK_PRIOR => Some(super::editor::handle_editor_nav(state, -page_step, 0, false)),
        VK_NEXT => Some(super::editor::handle_editor_nav(state, page_step, 0, false)),
        VK_HOME => Some(super::editor::handle_editor_line_edge(
            state,
            super::editor::LineEdgeMove::Home,
        )),
        VK_END => Some(super::editor::handle_editor_line_edge(
            state,
            super::editor::LineEdgeMove::End,
        )),
        _ => None,
    }
}

/// Routes one Ctrl+R/Ctrl+F/Ctrl+H key while the inline Find & Replace bar is focused.
fn route_find_bar_key(state: &mut WorkbenchState, virtual_key: u32, exact: u16) -> bool {
    if !state.shell.w6.find_replace.open {
        return false;
    }
    let mut find = std::mem::take(&mut state.shell.w6.find_replace);
    let handled = super::editor::handle_find_replace_key(state, &mut find, virtual_key, exact);
    find.sync_to_w6(state);
    state.shell.w6.find_replace = find;
    handled
}

/// Routes global workbench shortcuts in priority order, ensuring each chord hits one handler.
pub(crate) fn route_global_key(
    state: &mut WorkbenchState,
    virtual_key: u32,
    exact: u16,
    modifiers: u16,
) -> bool {
    if let Some(handled) = super::tabs::handle_tab_key_down(state, virtual_key, exact) {
        return handled;
    }
    if let Some(handled) = try_dispatch_live_keymap(state, virtual_key, exact) {
        return handled;
    }
    if let Some(mode) =
        super::dialog_events::match_global_quick_open_shortcut(state, virtual_key, modifiers)
    {
        state.shell.suppress_ctrl_char = match virtual_key { 0x4E => Some('n'), 0x41 => Some('a'), 0x47 => Some('g'), 0x45 => Some('e'), 0x4F => Some('o'), 0x50 => Some('p'), _ => None };
        if mode == crate::workbench_app::quick_open::QuickOpenMode::RecentFiles { super::recent_files::open_recent_files(state); } else if mode == crate::workbench_app::quick_open::QuickOpenMode::Symbols && virtual_key == super::file_structure::VK_F12 { super::file_structure::open_file_structure(state); } else { crate::workbench_app::messages::search_quick_open::open_quick_open(state, mode); }
        return true;
    }
    if super::chrome_shortcuts::handle_w10_key(state, virtual_key, modifiers)
        .is_some_and(|(handled, _)| handled)
    {
        return true;
    }
    if super::branch::handle_git_shortcut(state, virtual_key, exact, MOD_CONTROL, MOD_SHIFT) {
        return true;
    }
    if let Some(handled) =
        super::workbench_shortcuts::try_handle_workbench_shortcut(state, virtual_key, exact)
    {
        return handled;
    }
    if exact == MOD_CONTROL && super::handle_ctrl_shortcut(state, virtual_key) {
        return true;
    }
    if exact == MOD_CONTROL
        && let Some(handled) = super::editor::handle_editor_key(state, virtual_key, exact)
    {
        return handled;
    }
    false
}

/// Routes committed text input through the same priority-resolved target tree.
fn route_git_refs_filter_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    match virtual_key {
        VK_ESCAPE => state.shell.w6.close_git_log_refs_filter(),
        VK_BACK => {
            state.shell.w6.git_log_refs_filter.pop();
        }
        _ => {}
    }
    true
}

/// Routes Esc/keys into terminal or closes terminal find through the terminal chord handler.
pub(super) fn route_terminal_key(state: &mut WorkbenchState, virtual_key: u32, exact: u16) -> bool {
    if let Some(handled) = super::pointer_terminal::handle_terminal_chord(state, virtual_key, exact)
    {
        return handled;
    }
    super::editor::route_terminal_key(state, virtual_key, exact)
}

/// Dispatches non-default keymap presets and custom user overrides live during routing.
fn try_dispatch_live_keymap(state: &mut WorkbenchState, virtual_key: u32, exact: u16) -> Option<bool> {
    use super::keymap::{FocusScope, ResolvedKeyAction, resolve_key_event};
    use crate::workbench_app::picker::KeymapPreset;
    let preset = state.shell.w6.keymap_preset;
    let overrides = &state.shell.w6.keymap_overrides;
    if preset == KeymapPreset::IntelliJIdea && overrides.is_empty() {
        return None;
    }
    let scope = match state.shell.active_input {
        ActiveInput::Terminal => FocusScope::Terminal,
        ActiveInput::EditorFind => FocusScope::FindWidget,
        ActiveInput::Commit => FocusScope::Commit,
        ActiveInput::GitLogFilter => FocusScope::GitLog,
        _ if state.shell.w6.explorer_tree_focused => FocusScope::Project,
        _ => FocusScope::Editor,
    };
    let action = resolve_key_event(preset, overrides, scope, virtual_key, exact)?;
    match action {
        ResolvedKeyAction::QuickOpen(mode) => {
            if mode == crate::workbench_app::quick_open::QuickOpenMode::RecentFiles { super::recent_files::open_recent_files(state); } else if mode == crate::workbench_app::quick_open::QuickOpenMode::Symbols && virtual_key == super::file_structure::VK_F12 { super::file_structure::open_file_structure(state); } else { crate::workbench_app::messages::search_quick_open::open_quick_open(state, mode); }
            Some(true)
        }
        ResolvedKeyAction::ToggleLeftDock => {
            state.shell.toggle_panel(PanelId::Project);
            Some(true)
        }
        ResolvedKeyAction::ToggleRightDock => {
            state.shell.toggle_panel(PanelId::Outline);
            Some(true)
        }
        ResolvedKeyAction::ToggleBottomDock => {
            state.shell.toggle_panel(PanelId::Terminal);
            Some(true)
        }
        ResolvedKeyAction::FormatDocument => {
            Some(crate::workbench_app::messages::reduce_tools::format_save::format_selection_or_document(state))
        }
        ResolvedKeyAction::Rename => Some(super::diff_lsp_events::handle_rename_preview(state)),
        ResolvedKeyAction::GotoDefinition => {
            Some(super::diff_lsp_events::handle_go_to_definition(state))
        }
        ResolvedKeyAction::FindReferences => Some(super::diff_lsp_events::handle_find_references(state)),
        ResolvedKeyAction::NextDiagnostic => Some(super::editor::p7_keys::jump_diagnostic(state, true)),
        ResolvedKeyAction::PrevDiagnostic => Some(super::editor::p7_keys::jump_diagnostic(state, false)),
        ResolvedKeyAction::Save => {
            Some(super::with_notice(state, |c| c.execute_command("kode.save")))
        }
        ResolvedKeyAction::SaveAll => Some(super::with_notice(state, |c| {
            c.save_dirty_file_backed_documents().map(|_| ())
        })),
        ResolvedKeyAction::ReopenClosedTab => { state.shell.suppress_ctrl_char = Some('t'); Some(crate::workbench_app::tabs_state::reopen::reopen_closed_tab(state)) }
        _ => None,
    }
}
