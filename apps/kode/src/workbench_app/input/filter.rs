// @author kongweiguang

//! Control-character suppression and multiline text normalization for keyboard routing.

/// Builds the active `SearchQuery` with case, whole-word, regex, and brace-aware glob filters.
pub(crate) fn build_live_search_query(
    state: &super::WorkbenchState,
) -> kode_core::search::SearchQuery {
    let filters = &state.shell.w6.search_view.filters;
    let query = kode_core::search::SearchQuery::new(state.shell.search_query.clone())
        .with_case_sensitive(state.shell.search_case_sensitive)
        .with_whole_word(state.shell.search_whole_word)
        .with_regex(state.shell.search_regex)
        .with_respect_gitignore(!state.shell.w6.search_view.scope.include_ignored)
        .with_include_globs(kode_core::search::split_glob_patterns(&filters.include_spec))
        .with_exclude_globs(kode_core::search::split_glob_patterns(&filters.exclude_spec));
    super::dialog_events::search_modal::apply_modal_scope_filter(state, query)
}
/// Clears `search_view.refreshing` via `finish_refresh()` once search is no longer in flight.
pub(crate) fn sync_search_refresh_state(state: &mut super::WorkbenchState) -> bool {
    let is_searching = state
        .controller
        .try_borrow()
        .is_ok_and(|c| c.search_state() == crate::search_panel::SearchPanelState::Searching);
    if !is_searching && state.shell.w6.search_view.refreshing {
        state.shell.w6.search_view.finish_refresh();
        return true;
    }
    false
}
/// Starts or clears the workspace search generation from the live shell fields.
///
/// Invalid regex syntax while typing is tracked inline on `SearchPanelController::regex_error`
/// and intentionally does not emit a global error toast.
pub(crate) fn restart_search(state: &mut super::WorkbenchState) {
    let query = build_live_search_query(state);
    if let Ok(mut controller) = state.controller.try_borrow_mut() {
        match controller.start_live_search(query) {
            Ok(true) => {}
            Ok(false) => state.shell.w6.search_view.finish_refresh(),
            Err(error) => {
                state.shell.notice = Some(error);
                state.shell.w6.search_view.finish_refresh();
            }
        }
    }
    super::dialog_events::search_modal::sync_validation_and_preview(state);
    let _ = sync_search_refresh_state(state);
}

/// Returns whether `text` is the translated ASCII char or control byte of a Ctrl chord.
pub(super) fn is_suppressed_chord_text(text: &str, chord_char: char) -> bool {
    let mut chars = text.chars();
    let Some(ch) = chars.next() else { return false; };
    if chars.next().is_some() { return false; }
    if ch.eq_ignore_ascii_case(&chord_char) {
        return true;
    }
    let ctrl_byte = chord_char.to_ascii_lowercase() as u8;
    ctrl_byte.is_ascii_lowercase() && (ch as u32) == u32::from(ctrl_byte - b'a' + 1)
}

/// Identifies translated single control-character `WM_CHAR` events owned by `KeyInput`.
pub(super) fn is_single_control_char(text: &str) -> bool {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => ch.is_control(),
        _ => false,
    }
}

/// Normalizes CRLF/CR to LF and preserves tabs while stripping disallowed control bytes.
pub(super) fn normalize_multiline_text(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t')
        .collect()
}

/// Returns whether the active center Editor surface owns document editing input.
pub(super) fn editor_owns_input(state: &super::WorkbenchState) -> bool {
    if super::has_blocking_overlay(state)
        || state.shell.w6.explorer_tree_focused
        || state.shell.active_input != crate::workbench_app::shell_state::ActiveInput::Editor
    {
        return false;
    }
    let (diff_active, has_preview_snapshot) =
        state.controller.try_borrow().map_or((true, true), |c| {
            (c.is_diff_toolbar_active(), c.has_preview_snapshot())
        });
    state
        .shell
        .is_editor_input_active(crate::workbench_app::shell_state::CenterSurfaceInputs {
            diff_active,
            has_preview_snapshot,
        })
}

/// Polls background Explorer, Search, Terminal, Git, and LSP completions on idle/wake events.
pub(super) fn handle_async_wake(state: &mut super::WorkbenchState) -> bool {
    let _ = super::explorer_view::reconcile(state);
    let (changed, notices, toasts, lsp_intel, lsp_status, lsp_label) = {
        let Ok(mut controller) = state.controller.try_borrow_mut() else {
            return false;
        };
        let dirty = controller.poll_async_services();
        let intel = controller.poll_lsp_intel();
        let status = controller.lsp_server_status();
        let label = controller.lsp_status_label();
        let log = controller.git_log_mut();
        (dirty, log.take_async_notices(), log.take_async_toasts(), intel, status, label)
    };
    super::diff_lsp_events::sync_lsp_status(state, lsp_status, lsp_label);
    let search_settled = sync_search_refresh_state(state);
    crate::workbench_app::emit::statusbar::actions::sync_conflict_banner(state);
    let intel_changed = super::diff_lsp_events::apply_lsp_intel(state, lsp_intel);
    if let Some(last) = notices.into_iter().last() { state.shell.notice = Some(last); }
    let now_ms = crate::workbench_app::messages::feedback::current_epoch_ms();
    for (sev, msg) in toasts { state.shell.notifications.push_bridged_notice(sev, &msg, "Git", now_ms); }
    if (changed || search_settled) && state.shell.w6.find_in_files_open { super::dialog_events::search_modal::sync_modal_preview_context(state); }
    let anchored = super::explorer_view::reconcile(state);
    let revealed = reconcile_explorer_reveal(state);
    let wake = state.controller.try_borrow().ok().and_then(|c| c.wake_handle());
    crate::workbench_app::emit::editor::gutter_diff::ensure_head_blob_requested(state, wake.clone());
    let gutter_changed = crate::workbench_app::emit::editor::gutter_diff::poll_gutter_async(state)
        | crate::workbench_app::emit::editor::gutter_diff::refresh_active_gutter_debounced(state, wake);
    let _ = super::explorer_view::reconcile(state);
    changed || search_settled || intel_changed || revealed || gutter_changed || anchored
}

/// Scrolls the Explorer viewport to keep a newly located file visible after sync or async expand.
pub(crate) fn reconcile_explorer_reveal(state: &mut super::WorkbenchState) -> bool {
    if !state.shell.w6.pending_explorer_reveal {
        return false;
    }
    let Ok(controller) = state.controller.try_borrow() else {
        return false;
    };
    if controller.explorer_has_pending() {
        return false;
    }
    let Some(selected) =
        controller.selected_explorer_row_index(state.shell.w6.active_explorer_filter())
    else {
        state.shell.w6.pending_explorer_reveal = false;
        return false;
    };
    let diff = controller.is_diff_toolbar_active();
    let drawer = state
        .shell
        .drawer_mode_with_diff(state.shell.viewport_height, diff);
    let visible = crate::explorer::viewport::visible_rows(
        controller.pane_heights(),
        state.shell.viewport_height,
        drawer,
        diff,
        state.shell.w6.explorer_filter_open,
    )
    .max(1);
    let total = controller.explorer_total_rows(state.shell.w6.active_explorer_filter());
    drop(controller);
    state.shell.w6.pending_explorer_reveal = false;
    let cur = state.shell.w6.scroll.explorer;
    let target = if selected < cur || selected >= cur.saturating_add(visible) {
        selected
            .saturating_sub(visible / 2)
            .min(total.saturating_sub(visible))
    } else {
        cur
    };
    let changed = target != cur;
    state.shell.w6.scroll.explorer = target;
    changed
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use kode_core::WorkbenchSettings;
    use kpui::platform::PlatformEvent;
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::workbench_app::input::handle_platform_event;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
    use crate::workbench_app::shell_state::{SettingsState, TerminalShellChoice};
    use crate::workbench_app::theme::UiTheme;

    static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

    fn temp_workspace(label: &str) -> std::path::PathBuf {
        let seq = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kode-fix-p1-{label}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap_or_else(|e| panic!("write: {e}"));
        fs::write(dir.join("README.md"), "# Title\n").unwrap_or_else(|e| panic!("write md: {e}"));
        dir
    }

    fn key_down(vk: u32) -> PlatformEvent {
        PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: vk,
            pressed: true,
            modifiers: 0,
        }
    }

    #[test]
    fn hidden_editor_buffer_ignores_edits_while_diff_or_preview_is_active() {
        let dir = temp_workspace("surface-guard");
        let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
        let settings = SettingsState::default();
        let session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            settings,
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        let mut state =
            WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
        session
            .controller
            .borrow_mut()
            .open_file("README.md")
            .unwrap_or_else(|e| panic!("open md: {e}"));
        let before = session
            .controller
            .borrow()
            .active_buffer()
            .unwrap_or_else(|| panic!("missing buffer"))
            .read_text()
            .unwrap_or_default();

        // Activate Markdown Preview and send typing + Backspace + Delete + Tab.
        session
            .controller
            .borrow_mut()
            .preview_active_markdown()
            .unwrap_or_else(|e| panic!("preview md: {e}"));
        state.shell.preview_active = true;
        let typing = PlatformEvent::TextInput {
            window: WindowId::INVALID,
            text: "X".to_string(), from_ime: false,
        };
        assert!(!handle_platform_event(&mut state, &typing));
        assert!(!handle_platform_event(&mut state, &key_down(0x08)));
        assert!(!handle_platform_event(&mut state, &key_down(0x2E)));
        assert!(!handle_platform_event(&mut state, &key_down(0x09)));

        // Switch to Diff overlay active while preview closes.
        state.shell.preview_active = false;
        session.controller.borrow_mut().clear_preview();
        session.controller.borrow_mut().set_diff_view_active(true);
        assert!(!handle_platform_event(&mut state, &typing));
        assert!(!handle_platform_event(&mut state, &key_down(0x08)));
        assert!(!handle_platform_event(&mut state, &key_down(0x0D)));

        let after = session
            .controller
            .borrow()
            .active_buffer()
            .unwrap_or_else(|| panic!("missing buffer"))
            .read_text()
            .unwrap_or_default();
        assert_eq!(after, before);
        assert!(
            !session
                .controller
                .borrow()
                .active_buffer()
                .unwrap_or_else(|| panic!("missing buffer"))
                .is_dirty()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_jsonc_roundtrip_hydrates_workbench_and_tab_uses_persisted_size() {
        let dir = temp_workspace("settings-roundtrip");
        let settings_path = dir.join("user-settings.jsonc");
        let initial = SettingsState::default().with_file_path(settings_path.clone());
        let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
        let mut session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            initial,
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsTabSize(2))
            .unwrap_or_else(|e| panic!("tab size failed: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsSetShell(TerminalShellChoice::Cmd))
            .unwrap_or_else(|e| panic!("shell failed: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SetTheme(UiTheme::Light))
            .unwrap_or_else(|e| panic!("theme failed: {e}"));
        session
            .dispatch_message(WorkbenchMsg::SettingsToggleGitAutoRefresh)
            .unwrap_or_else(|e| panic!("git auto refresh toggle failed: {e}"));
        assert!(!session.controller.borrow().git_auto_refresh());

        // Reload from the exact same isolated JSONC file (never touching real user AppData).
        let reloaded = SettingsState::load_from_file(&settings_path)
            .unwrap_or_else(|e| panic!("reload failed: {e}"));
        assert_eq!(reloaded.tab_size, 2);
        assert_eq!(reloaded.terminal_shell, TerminalShellChoice::Cmd);
        assert_eq!(reloaded.theme, UiTheme::Light);

        let host2 = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
        let session2 = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            reloaded,
            host2,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime2 init failed: {e}"));
        let loaded_shell = session2
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state read failed: {e}"))
            .0
            .shell
            .clone();
        assert_eq!(loaded_shell.theme, UiTheme::Light);
        assert_eq!(loaded_shell.settings.tab_size, 2);
        assert_eq!(
            loaded_shell.settings.terminal_shell,
            TerminalShellChoice::Cmd
        );

        let mut state2 =
            WorkbenchState::new(std::rc::Rc::clone(&session2.controller), WindowId::INVALID);
        state2.shell = loaded_shell;
        let before = session2
            .controller
            .borrow()
            .active_buffer()
            .unwrap_or_else(|| panic!("missing buffer"))
            .read_text()
            .unwrap_or_default();
        assert!(handle_platform_event(&mut state2, &key_down(0x09)));
        let after = session2
            .controller
            .borrow()
            .active_buffer()
            .unwrap_or_else(|| panic!("missing buffer"))
            .read_text()
            .unwrap_or_default();
        assert_eq!(after, format!("  {before}"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn async_wake_reports_redraw_on_diagnostics_update() {
        let dir = temp_workspace("async-diag");
        let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
        let session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            SettingsState::default(),
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        let mut state =
            WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
        // Drain any startup Explorer expansion completion before verifying idle state.
        for _ in 0..8 {
            if !handle_platform_event(&mut state, &PlatformEvent::WakeRequested) {
                break;
            }
        }
        // Idle poll with no updates returns false.
        assert!(!handle_platform_event(
            &mut state,
            &PlatformEvent::WakeRequested
        ));
        let stamp = session
            .controller
            .borrow()
            .active_stamp()
            .unwrap_or_else(|| panic!("expected active LSP stamp"));
        let source = session
            .controller
            .borrow()
            .active_buffer()
            .unwrap_or_else(|| panic!("missing buffer"))
            .read_text()
            .unwrap_or_default();
        let notif = kode_lsp::StampedDiagnostics {
            stamp,
            params: kode_lsp::DiagnosticsParams {
                uri: "file:///main.rs".to_string(),
                version: Some(stamp.revision),
                diagnostics: Vec::new(),
            },
        };
        assert_eq!(
            session.controller.borrow_mut().inject_diagnostics_for_test(
                &notif,
                "file:///main.rs",
                stamp.revision,
                &source
            ),
            Ok(true)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wheel_scroll_routes_to_diff_without_scrolling_hidden_editor() {
        let dir = temp_workspace("wheel-diff");
        let long_content: String = (0..120).map(|i| format!("let line_{i} = {i};\n")).collect();
        fs::write(dir.join("main.rs"), &long_content).unwrap_or_else(|e| panic!("write: {e}"));
        let run = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .current_dir(&dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git failed: {e}"));
            assert!(status.status.success(), "git {args:?} failed");
        };
        run(&["init"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test"]);
        run(&["add", "main.rs"]);
        run(&["commit", "-m", "init"]);
        let modified = long_content.replace("let line_10 = 10;", "let line_10 = 999;");
        fs::write(dir.join("main.rs"), &modified).unwrap_or_else(|e| panic!("modify: {e}"));

        let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
        let session = create_workbench_runtime_with_settings(
            &WorkbenchSettings::new(),
            SettingsState::default(),
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        let mut state =
            WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
        {
            let mut controller = session.controller.borrow_mut();
            controller
                .open_file("main.rs")
                .unwrap_or_else(|e| panic!("open: {e}"));
            controller
                .git_log_mut()
                .open_diff_path("main.rs", kode_git::DiffCompareMode::IndexVsWorktree)
                .unwrap_or_else(|e| panic!("open diff: {e}"));
            controller.git_log_mut().set_diff_viewport_rows(4);
            controller.sync_diff_active();
        }
        let editor_before = session.controller.borrow().active_view_state().scroll_line;
        let diff_before = session
            .controller
            .borrow()
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing diff"))
            .scroll_row;
        let wheel_down = PlatformEvent::PointerWheel {
            window: WindowId::INVALID,
            delta: kpui::prelude::Point::new(Px(0.0), Px(-120.0)),
        };
        assert!(handle_platform_event(&mut state, &wheel_down));
        let editor_after = session.controller.borrow().active_view_state().scroll_line;
        let diff_after = session
            .controller
            .borrow()
            .git_log()
            .diff_projection()
            .unwrap_or_else(|| panic!("missing diff"))
            .scroll_row;
        assert_eq!(editor_after, editor_before);
        assert!(diff_after > diff_before);
        let _ = fs::remove_dir_all(&dir);
    }
}
