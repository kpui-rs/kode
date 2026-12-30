// @author kongweiguang
#![deny(unsafe_code)]

//! Focus save/restore lifecycle and focused-panel resolution for the workbench shell.

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId, PopupKind, ShellState};

/// Returns whether a real editor document (not the built-in Welcome surface) is active.
///
/// Pointer routing uses this to gate editor focus capture and context menus: an empty welcome-only
/// view must never transfer keyboard focus into the editor or open its context menu.
pub(crate) fn editor_document_active(state: &WorkbenchState) -> bool {
    state
        .controller
        .try_borrow()
        .is_ok_and(|controller| controller.has_active_editor_document())
}

/// Focus origin captured before a popup or modal takes keyboard ownership.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusOrigin {
    Editor,
    ExplorerTree,
    ExplorerFilter,
    TextInput(ActiveInput),
    Panel(PanelId),
}

impl ShellState {
    /// Transfers keyboard focus to the Center Editor and clears every competing focus owner.
    ///
    /// This is the single canonical "a pointer/gesture landed inside the editor" transition used
    /// by pointer routing. It mirrors exactly what `input::filter::editor_owns_input` requires:
    /// the active input must be `Editor`, the Explorer tree must not hold keyboard focus, and any
    /// stale panel/find/commit text sinks must be dropped so a following gesture edits the
    /// document instead of a sidebar. Callers on the editor surface (confirmed by hit-testing)
    /// thereby guarantee `editor_owns_input(state) == true` whenever a real document is active and
    /// no blocking overlay is open.
    pub(crate) fn focus_editor(&mut self) {
        self.active_input = ActiveInput::Editor;
        self.w6.explorer_tree_focused = false;
        self.w6.explorer_click.reset();
        self.w6.explorer_filter_focused = false;
        self.w6.git_log_refs_filter_focused = false;
        self.panel_focus = None;
    }
}

/// Returns whether `state` currently has a popup or modal that owns focus above the workbench.
pub(crate) fn shell_overlay_open(shell: &ShellState) -> bool {
    shell.settings_open
        || shell.open_popup.is_some()
        || shell.overflow_zone.is_some()
        || shell.new_entry_prompt.is_some()
        || shell.push_preview_open
        || shell.plugin_gui.consent_dialog_open
        || shell.w6.quick_open.open
        || shell.w6.recent_files.open
        || shell.w6.file_structure.open
        || shell.w6.floating_picker.open
        || shell.w6.floating_picker.recorder.active
        || shell.w6.find_in_files_open
        || shell.w6.rebase_dialog.is_some()
        || shell.w6.tab_menu.is_open()
        || shell.w6.explorer_menu_target.is_some()
        || shell.w6.editor_context_menu.is_some()
        || shell.w6.explorer_rename_prompt.is_some()
        || shell.w6.explorer_trash_confirm.is_some()
}

/// Captures the current shell focus origin, preferring the innermost active target.
pub(crate) fn capture_shell_focus(shell: &ShellState) -> FocusOrigin {
    if shell.w6.explorer_filter_focused {
        return FocusOrigin::ExplorerFilter;
    }
    if shell.w6.explorer_tree_focused && shell.active_input == ActiveInput::Editor {
        return FocusOrigin::ExplorerTree;
    }
    match shell.active_input {
        ActiveInput::Editor => {
            if let Some(panel) = shell.panel_focus {
                FocusOrigin::Panel(panel)
            } else {
                FocusOrigin::Editor
            }
        }
        input => FocusOrigin::TextInput(input),
    }
}

/// Returns whether a panel can actually accept focus in the current shell layout.
pub(crate) fn panel_accepts_focus(shell: &ShellState, panel: PanelId) -> bool {
    if !shell.is_active(panel) {
        return false;
    }
    match panel {
        PanelId::Project | PanelId::Search | PanelId::Commit => shell.left.open,
        PanelId::Outline | PanelId::Plugins | PanelId::Notifications | PanelId::Preview => {
            shell.right.open
        }
        PanelId::Git | PanelId::Terminal | PanelId::Problems | PanelId::Output => shell.bottom.open,
    }
}

/// Returns whether a captured origin still exists in the live shell state.
pub(crate) fn origin_is_available(shell: &ShellState, origin: FocusOrigin) -> bool {
    match origin {
        FocusOrigin::Editor => true,
        FocusOrigin::ExplorerTree | FocusOrigin::ExplorerFilter => {
            panel_accepts_focus(shell, PanelId::Project)
        }
        FocusOrigin::Panel(panel) => panel_accepts_focus(shell, panel),
        FocusOrigin::TextInput(input) => text_input_is_available(shell, input),
    }
}

/// Returns whether one text sink still maps to a visible and active shell target.
fn text_input_is_available(shell: &ShellState, input: ActiveInput) -> bool {
    match input {
        ActiveInput::Editor => true,
        ActiveInput::Search => panel_accepts_focus(shell, PanelId::Search),
        ActiveInput::Commit => panel_accepts_focus(shell, PanelId::Commit),
        ActiveInput::Terminal => panel_accepts_focus(shell, PanelId::Terminal),
        ActiveInput::GitLogFilter => panel_accepts_focus(shell, PanelId::Git),
        ActiveInput::EditorFind => shell.w6.find_replace.open,
        ActiveInput::BranchFilter | ActiveInput::NewBranch => {
            shell.open_popup == Some(PopupKind::Branch)
        }
        ActiveInput::SearchInclude | ActiveInput::SearchExclude | ActiveInput::SearchReplace => {
            panel_accepts_focus(shell, PanelId::Search)
        }
    }
}

/// Applies one captured origin when still valid, otherwise uses the strict fallback chain.
pub(crate) fn restore_shell_focus(
    shell: &mut ShellState,
    origin: FocusOrigin,
    has_active_editor: bool,
    current_panel: Option<PanelId>,
) {
    if origin_is_available(shell, origin) {
        apply_shell_origin(shell, origin);
        shell.reconcile_active_input();
        return;
    }
    if has_active_editor {
        apply_shell_origin(shell, FocusOrigin::Editor);
        shell.reconcile_active_input();
        return;
    }
    if let Some(panel) = current_panel.filter(|panel| panel_accepts_focus(shell, *panel)) {
        focus_shell_panel(shell, panel);
        return;
    }
    apply_shell_origin(shell, FocusOrigin::Editor);
    shell.reconcile_active_input();
}

/// Writes a validated origin onto the shell focus fields.
fn apply_shell_origin(shell: &mut ShellState, origin: FocusOrigin) {
    shell.w6.explorer_tree_focused = false;
    shell.w6.explorer_filter_focused = false;
    shell.panel_focus = None;
    match origin {
        FocusOrigin::Editor => shell.active_input = ActiveInput::Editor,
        FocusOrigin::ExplorerTree => {
            shell.active_input = ActiveInput::Editor;
            shell.w6.explorer_tree_focused = true;
            shell.panel_focus = Some(PanelId::Project);
        }
        FocusOrigin::ExplorerFilter => {
            shell.active_input = ActiveInput::Editor;
            shell.w6.explorer_filter_focused = true;
            shell.w6.explorer_tree_focused = true;
            shell.panel_focus = Some(PanelId::Project);
        }
        FocusOrigin::TextInput(input) => {
            shell.active_input = input;
            if let Some(panel) = input_panel(input) {
                shell.panel_focus = Some(panel);
            }
        }
        FocusOrigin::Panel(panel) => {
            if let Some(input) = panel_default_input(panel) {
                shell.active_input = input;
            } else {
                shell.active_input = ActiveInput::Editor;
            }
            shell.panel_focus = Some(panel);
        }
    }
}

/// Maps a panel to its dedicated text input sink, if one exists.
pub(crate) const fn panel_default_input(panel: PanelId) -> Option<ActiveInput> {
    match panel {
        PanelId::Search => Some(ActiveInput::Search),
        PanelId::Commit => Some(ActiveInput::Commit),
        PanelId::Terminal => Some(ActiveInput::Terminal),
        PanelId::Git => Some(ActiveInput::GitLogFilter),
        _ => None,
    }
}

/// Maps a text input sink back to its owning panel.
pub(crate) const fn input_panel(input: ActiveInput) -> Option<PanelId> {
    match input {
        ActiveInput::Search
        | ActiveInput::SearchInclude
        | ActiveInput::SearchExclude
        | ActiveInput::SearchReplace => Some(PanelId::Search),
        ActiveInput::Commit => Some(PanelId::Commit),
        ActiveInput::Terminal => Some(PanelId::Terminal),
        ActiveInput::GitLogFilter => Some(PanelId::Git),
        _ => None,
    }
}

/// Gives keyboard focus to one visible panel using its most natural input sink.
pub(crate) fn focus_shell_panel(shell: &mut ShellState, panel: PanelId) {
    shell.panel_focus = Some(panel);
    shell.w6.explorer_filter_focused = false;
    shell.w6.explorer_tree_focused = false;
    match panel {
        PanelId::Project => {
            shell.active_input = ActiveInput::Editor;
            shell.w6.explorer_tree_focused = true;
        }
        PanelId::Search => shell.active_input = ActiveInput::Search,
        PanelId::Commit => shell.active_input = ActiveInput::Commit,
        PanelId::Terminal => shell.active_input = ActiveInput::Terminal,
        PanelId::Git => {
            shell.active_input = ActiveInput::Editor;
            shell.w6.git_log_refs_filter_focused = false;
        }
        _ => shell.active_input = ActiveInput::Editor,
    }
}

/// Returns the panel that owns keyboard focus right now, if any.
pub(crate) fn focused_shell_panel(shell: &ShellState) -> Option<PanelId> {
    if shell.w6.explorer_filter_focused || shell.w6.explorer_tree_focused {
        return Some(PanelId::Project);
    }
    if let Some(panel) = input_panel(shell.active_input) {
        return Some(panel);
    }
    shell
        .panel_focus
        .filter(|panel| panel_accepts_focus(shell, *panel))
}

/// Reconciles focus capture/restore across overlay open and close transitions.
pub(crate) fn reconcile_shell_focus_lifecycle(shell: &mut ShellState) {
    let open = shell_overlay_open(shell);
    if open {
        if shell.focus_origin.is_none() && !shell.focus_overlay_open {
            shell.focus_origin = Some(capture_shell_focus(shell));
        }
        shell.focus_overlay_open = true;
        return;
    }
    if shell.focus_overlay_open {
        shell.focus_overlay_open = false;
        if let Some(origin) = shell.focus_origin.take() {
            let current_panel = shell.panel_focus;
            restore_shell_focus(shell, origin, true, current_panel);
        }
    }
}

/// Reconciles focus for a full `WorkbenchState`, using controller awareness for fallbacks.
pub(crate) fn reconcile_state_focus(state: &mut WorkbenchState) {
    let has_editor = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.active_view_id().is_some());
    let open = shell_overlay_open(&state.shell)
        || state.w10.shortcuts_modal.is_open()
        || state.w10.stripe_menu.is_open()
        || state.lsp_bridge.rename_preview().open
        || state
            .controller
            .try_borrow()
            .is_ok_and(|c| c.pending_close_report().is_some());
    if open {
        if state.shell.focus_origin.is_none() && !state.shell.focus_overlay_open {
            state.shell.focus_origin = Some(capture_shell_focus(&state.shell));
        }
        state.shell.focus_overlay_open = true;
        return;
    }
    if state.shell.focus_overlay_open {
        state.shell.focus_overlay_open = false;
        if let Some(origin) = state.shell.focus_origin.take() {
            let current_panel = state.shell.panel_focus;
            restore_shell_focus(&mut state.shell, origin, has_editor, current_panel);
            state.shell.reconcile_active_input();
        }
    }
}

/// Applies the panel toggle rule: unfocused open panel focuses first, focused hides.
pub(crate) fn toggle_panel_focus_rule(state: &mut WorkbenchState, panel: PanelId) {
    state.shell.open_popup = None;
    let placement_area = state.shell.placement(panel).zone.dock_area();
    let dock = state.shell.dock(placement_area);
    let open_active = dock.open && dock.active == panel && !state.shell.placement(panel).hidden;
    let focused = focused_shell_panel(&state.shell) == Some(panel);
    if open_active && focused {
        if panel == PanelId::Terminal
            && let Ok(controller) = state.controller.try_borrow()
        {
            controller.detach_terminal_view();
        }
        match placement_area {
            crate::workbench_app::shell_state::DockArea::Left => state.shell.left.open = false,
            crate::workbench_app::shell_state::DockArea::Right => state.shell.right.open = false,
            crate::workbench_app::shell_state::DockArea::Bottom => state.shell.bottom.open = false,
        }
        if state.shell.panel_focus == Some(panel) {
            state.shell.panel_focus = None;
        }
        state.shell.reconcile_active_input();
        return;
    }
    state.shell.placements[panel.raw() as usize].hidden = false;
    match placement_area {
        crate::workbench_app::shell_state::DockArea::Left => {
            state.shell.left.open = true;
            state.shell.left.active = panel;
        }
        crate::workbench_app::shell_state::DockArea::Right => {
            state.shell.right.open = true;
            state.shell.right.active = panel;
        }
        crate::workbench_app::shell_state::DockArea::Bottom => {
            state.shell.bottom.open = true;
            state.shell.bottom.active = panel;
        }
    }
    focus_shell_panel(&mut state.shell, panel);
    if panel == PanelId::Terminal {
        let command = state.shell.settings.terminal_shell.command();
        crate::workbench_app::sync_terminal_geometry_for_state(state);
        let _ = super::with_notice(state, |c| c.ensure_default_terminal(command));
    } else if panel == PanelId::Git {
        let _ = super::with_notice(state, |c| {
            let _ = c.git_log_mut().refresh();
            Ok(())
        });
    } else if panel == PanelId::Commit {
        state.shell.active_input = ActiveInput::Commit;
        let _ = super::with_notice(state, |c| {
            c.refresh_git_state();
            Ok(())
        });
    }
    state.shell.reconcile_active_input();
}
