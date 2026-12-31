// @author kongweiguang
#![deny(unsafe_code)]

//! Reducer actions for LSP Peek jump, editable Rename confirm, Code Actions, and Workspace Symbols.

use kode_core::i18n::ArgValue;

use super::super::WorkbenchState;
use crate::workbench_app::i18n::{tr, tr_args};

/// Jumps to the selected Peek Definition / References location and records nav history.
pub(super) fn reduce_lsp_jump_peek(state: &mut WorkbenchState, index: usize) -> Result<(), String> {
    let target = state.lsp_bridge.peek().locations.get(index).cloned();
    let origin = state.lsp_bridge.peek().origin.clone().or_else(|| {
        state
            .controller
            .try_borrow()
            .ok()
            .and_then(|c| c.lsp_origin_at_offset(c.active_view_state().offset))
    });
    crate::workbench_app::input::diff_lsp_events::async_navigation::clear_hover(state);
    state.lsp_bridge.close_popups();
    let Some(target) = target else {
        return Ok(());
    };
    super::super::reduce::controller_mut(state)?.open_lsp_location(&target)?;
    if let Some(from) = origin {
        let _ = state.lsp_bridge.record_navigation_jump(from, target);
    }
    Ok(())
}

/// Applies the user-confirmed Rename plan, re-querying `rust-analyzer` if `new_name` was edited.
pub(super) fn reduce_lsp_confirm_rename(state: &mut WorkbenchState) -> Result<(), String> {
    let edited_name = state.lsp_bridge.rename_preview().new_name.trim().to_owned();
    let symbol = state.lsp_bridge.rename_preview().symbol.clone();
    let cached_name = state.lsp_bridge.intel().active_rename_query_name.trim().to_owned();
    let cached_plan = state.lsp_bridge.intel_mut().take_pending_rename();
    state.lsp_bridge.close_popups();
    if edited_name.is_empty() || edited_name == symbol {
        return Ok(());
    }
    if edited_name != cached_name {
        let request = crate::workbench_app::lsp::real_ops::async_aux::AuxRequest::Rename {
            symbol, new_name: edited_name, apply: true,
        };
        return crate::workbench_app::input::diff_lsp_events::async_aux::begin(state, request);
    }
    let Some(plan) = cached_plan else { return Ok(()); };
    let count = super::super::reduce::controller_mut(state)?.lsp_apply_pending_rename(&plan)?;
    state.shell.notice = Some(tr_args(
        "dialog-lsp-rename-applied",
        &[("count", ArgValue::Int(count as i64))],
    ));
    Ok(())
}

/// Opens the anchored Quick Fix menu at the active caret (built-in JSON/JSONC or live LSP).
pub(super) fn reduce_open_quick_fix_menu(state: &mut WorkbenchState) {
    let fixes = crate::workbench_app::lsp::sync::json_diag::quick_fix::collect_at_cursor(state);
    if !fixes.is_empty() {
        crate::workbench_app::input::diff_lsp_events::async_navigation::clear_hover(state);
        state.lsp_bridge.close_popups();
        state.lsp_bridge.intel_mut().open_builtin_code_actions(fixes);
        return;
    }
    let _ = crate::workbench_app::input::diff_lsp_events::handle_code_actions(state);
}

/// Applies a selected Quick-Fix / Code Action's workspace edit atomically.
pub(super) fn reduce_lsp_apply_code_action(
    state: &mut WorkbenchState,
    index: usize,
) -> Result<(), String> {
    let builtin = state.lsp_bridge.intel().code_actions.builtin_fix_for(index);
    let entry = state.lsp_bridge.intel().code_actions.items.get(index).cloned();
    if let Some(fix) = builtin {
        let _ = crate::workbench_app::lsp::sync::json_diag::quick_fix::apply_quick_fix(state, fix);
        return Ok(());
    }
    state.lsp_bridge.close_popups();
    let Some(entry) = entry else {
        return Ok(());
    };
    let Some(plan) = entry.plan else {
        if crate::workbench_app::input::diff_lsp_events::dispatch_code_action_command(state, index) {
            return Ok(());
        }
        state.shell.notice = Some(tr("dialog-lsp-code-action-no-edit"));
        return Ok(());
    };
    let count = super::super::reduce::controller_mut(state)?.lsp_apply_pending_rename(&plan)?;
    state.shell.notice = Some(tr_args(
        "dialog-lsp-code-action-applied",
        &[
            ("title", ArgValue::Str(&entry.title)),
            ("count", ArgValue::Int(count as i64)),
        ],
    ));
    Ok(())
}

/// Jumps directly to the chosen Workspace Symbol location and records nav history.
pub(super) fn reduce_lsp_jump_workspace_symbol(
    state: &mut WorkbenchState,
    index: usize,
) -> Result<(), String> {
    let sym = state
        .lsp_bridge
        .intel()
        .workspace_symbols
        .items
        .get(index)
        .cloned();
    let origin = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.lsp_origin_at_offset(c.active_view_state().offset));
    state.lsp_bridge.close_popups();
    let Some(sym) = sym else {
        return Ok(());
    };
    let target = kode_lsp::NavLocation {
        path: sym.path,
        line: sym.line,
        col: sym.col,
    };
    super::super::reduce::controller_mut(state)?.open_lsp_location(&target)?;
    if let Some(from) = origin {
        let _ = state.lsp_bridge.record_navigation_jump(from, target);
    }
    Ok(())
}

/// Jumps to a Problems panel diagnostic location and applies a built-in JSON quick fix
/// or triggers LSP `textDocument/codeAction`.
pub(super) fn reduce_problems_quick_fix(
    state: &mut WorkbenchState,
    location_id: u64,
) -> Result<(), String> {
    let hover_hint =
        crate::workbench_app::lsp::sync::json_diag::quick_fix::active_hover_json_hint(state);
    super::super::reduce_tools::open_location(state, location_id)?;
    state.shell.active_input = crate::workbench_app::shell_state::ActiveInput::Editor;
    if crate::workbench_app::lsp::sync::json_diag::quick_fix::try_apply_at_cursor_or_hover(
        state,
        hover_hint.as_ref(),
    ) {
        return Ok(());
    }
    let _ = crate::workbench_app::input::diff_lsp_events::handle_code_actions(state);
    Ok(())
}

/// Applies Problems panel toolbar and tree actions (severity chips, scope, expand/collapse).
pub(super) fn reduce_problems_action(state: &mut WorkbenchState, payload: u64) -> Result<(), String> {
    use crate::workbench_app::emit::bottom::problems::{
        ACTION_CLEAR_FILTERS, ACTION_COLLAPSE_ALL, ACTION_EXPAND_ALL, ACTION_SCOPE_CURRENT,
        ACTION_SCOPE_PROJECT, ACTION_TOGGLE_ERRORS, ACTION_TOGGLE_FILE_BASE, ACTION_TOGGLE_INFO,
        ACTION_TOGGLE_WARNINGS, ProblemsScope,
    };
    if payload >= ACTION_TOGGLE_FILE_BASE {
        let path_id = payload & !ACTION_TOGGLE_FILE_BASE;
        if let Some(path) = super::lookup_interned(state, path_id) {
            state.shell.w6.problems_panel.toggle_file(&path);
        }
        return Ok(());
    }
    let panel = &mut state.shell.w6.problems_panel;
    match payload {
        ACTION_TOGGLE_ERRORS => panel.show_errors = !panel.show_errors,
        ACTION_TOGGLE_WARNINGS => panel.show_warnings = !panel.show_warnings,
        ACTION_TOGGLE_INFO => panel.show_info = !panel.show_info,
        ACTION_CLEAR_FILTERS => panel.clear_severity_filters(),
        ACTION_SCOPE_CURRENT => {
            panel.scope = ProblemsScope::CurrentFile;
            state.shell.problems_project = false;
        }
        ACTION_SCOPE_PROJECT => {
            panel.scope = ProblemsScope::Workspace;
            state.shell.problems_project = true;
        }
        ACTION_EXPAND_ALL => panel.expand_all(),
        ACTION_COLLAPSE_ALL => {
            let project_scope = state.shell.problems_project;
            let items = state
                .controller
                .try_borrow()
                .map(|c| c.problems_projection(project_scope))
                .unwrap_or_default();
            state.shell.w6.problems_panel.collapse_all(&items);
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn problems_quick_fix_jumps_to_diagnostic_location_and_handles_missing_lsp() {
        let dir = std::env::temp_dir().join(format!(
            "kode-problems-qf-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("sample.rs");
        let _ = std::fs::write(&file, "fn a() {}\nfn b() {}\n");
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            crate::workbench_app::shell_state::SettingsState::default(),
            kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
                kpui::prelude::Px(1280.0),
                kpui::prelude::Px(820.0),
            )),
            &dir,
            kpui::prelude::WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime failed: {e}"));
        let loc_id = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .paths
            .borrow_mut()
            .intern_location("sample.rs", 2, 1);
        session
            .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::W9(
                crate::workbench_app::messages::git_log_lsp::W9Msg::ProblemsQuickFix(loc_id),
            ))
            .unwrap_or_else(|e| panic!("quick fix dispatch failed: {e}"));
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            st.0.shell.active_input,
            crate::workbench_app::shell_state::ActiveInput::Editor
        );
        let loc = st
            .0
            .controller
            .borrow()
            .active_nav_location()
            .unwrap_or_else(|| panic!("expected active location"));
        assert_eq!(loc.1, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
