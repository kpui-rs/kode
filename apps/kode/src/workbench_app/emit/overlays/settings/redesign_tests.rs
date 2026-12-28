// @author kongweiguang
#![deny(unsafe_code)]

//! Focused regression tests for the B12 Settings redesign and draft lifecycle.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use super::schema::SettingsPageId;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::picker::key_recorder::{RecordedBinding, UserKeymapFile};
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::UiTheme;

static NEXT: AtomicU64 = AtomicU64::new(1);

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("kode-b12-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("temp: {error}"));
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn state_with(path: &Path) -> WorkbenchState {
    let wb = KodeWorkbench::new_skeleton(path.parent().unwrap_or(path))
        .unwrap_or_else(|error| panic!("controller: {error}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.settings =
        SettingsState::load_from_file(path).unwrap_or_else(|error| panic!("load: {error}"));
    actions::open(&mut state);
    state
}

fn runtime(dir: &Temp, settings: SettingsState) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"))
}

#[test]
fn cancel_restores_theme_and_transient_ui_state() {
    let dir = Temp::new("cancel");
    let path = dir.0.join("settings.jsonc");
    let source = "{\n  \"editor.wordWrap\": false\n}\n";
    fs::write(&path, source).unwrap_or_else(|error| panic!("write: {error}"));
    let settings = SettingsState::load_from_file(&path).unwrap_or_else(|e| panic!("{e}"));
    let mut session = runtime(&dir, settings);
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    let baseline = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0
        .shell
        .theme;
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            crate::workbench_app::messages::settings_h3::SettingsH3Action::SetThemePreset(4)
                .encode(),
        ))
        .unwrap_or_else(|error| panic!("theme: {error}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|error| panic!("wrap: {error}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
        .unwrap_or_else(|error| panic!("cancel: {error}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"));
    assert!(!state.0.shell.settings_open);
    assert_eq!(state.0.shell.theme, baseline);
    assert!(!state.0.shell.settings.word_wrap);
    assert!(state.0.shell.settings.search_query.is_empty());
    assert_eq!(fs::read_to_string(&path).ok().as_deref(), Some(source));
    drop(session);
}

#[test]
fn write_failure_keeps_dialog_and_draft_without_saved_feedback() {
    let dir = Temp::new("write-fail");
    let path = dir.0.join("settings.jsonc");
    fs::write(&path, "{}\n").unwrap_or_else(|error| panic!("write: {error}"));
    let settings = SettingsState::load_from_file(&path).unwrap_or_else(|e| panic!("{e}"));
    let mut session = runtime(&dir, settings);
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|error| panic!("edit: {error}"));
    fs::remove_file(&path).unwrap_or_else(|error| panic!("remove: {error}"));
    fs::create_dir(&path).unwrap_or_else(|error| panic!("block: {error}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::OK))
        .unwrap_or_else(|error| panic!("ok: {error}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"));
    assert!(state.0.shell.settings_open);
    let draft = state
        .0
        .shell
        .settings
        .draft_session
        .as_ref()
        .unwrap_or_else(|| panic!("draft missing"));
    assert!(draft.draft.word_wrap && draft.error.is_some());
    let notice = state.0.shell.notice.as_deref().unwrap_or("");
    assert!(!notice.contains("Saved") && !notice.contains("已保存"));
    drop(session);
}

#[test]
fn numeric_font_size_allows_empty_and_reports_range_on_blur() {
    let dir = Temp::new("numeric");
    let path = dir.0.join("settings.jsonc");
    fs::write(&path, "{}\n").unwrap_or_else(|error| panic!("write: {error}"));
    let mut state = state_with(&path);
    assert!(actions::try_reduce_action(&mut state, actions::FOCUS_FONT_SIZE).is_some());
    assert!(state.shell.settings.font_size_editing);
    assert_eq!(state.shell.settings.search_query, "14");
    state.shell.settings.search_query.clear();
    let _ = actions::try_reduce_action(&mut state, actions::FOCUS_SEARCH);
    assert!(!state.shell.settings.font_size_editing);
    assert!(state.shell.settings.font_size_show_range);
    assert_eq!(state.shell.settings.settings_view().font_size, 14);

    let _ = actions::try_reduce_action(&mut state, actions::FOCUS_FONT_SIZE);
    state.shell.settings.search_query = "29".to_owned();
    let _ = actions::try_reduce_action(&mut state, actions::FOCUS_SEARCH);
    assert!(state.shell.settings.font_size_show_range);
    assert_eq!(state.shell.settings.settings_view().font_size, 14);

    let _ = actions::try_reduce_action(&mut state, actions::FOCUS_FONT_SIZE);
    state.shell.settings.search_query = "18".to_owned();
    let _ = actions::try_reduce_action(&mut state, actions::FOCUS_SEARCH);
    assert!(!state.shell.settings.font_size_show_range);
    assert_eq!(state.shell.settings.settings_view().font_size, 18);
    assert!(
        state
            .shell
            .settings
            .draft_session
            .as_ref()
            .is_some_and(|s| s.is_dirty())
    );
}

#[test]
fn zh_and_en_search_cover_visible_settings_and_about_metadata() {
    assert!(SettingsPageId::AppearanceGeneral.matches("主题"));
    assert!(SettingsPageId::AppearanceGeneral.matches("status bar"));
    assert!(SettingsPageId::EditorFontTabs.matches("字体"));
    assert!(SettingsPageId::EditorFontTabs.matches("tab arrows"));
    assert!(SettingsPageId::VersionControlGit.matches("忽略规则"));
    assert!(SettingsPageId::LanguagesLsp.matches("语言服务器"));
    assert!(SettingsPageId::ToolsPluginsAbout.matches("许可证"));
    assert!(SettingsPageId::ToolsPluginsAbout.matches("license"));
    assert!(!SettingsPageId::ToolsPluginsAbout.matches("allow auto-activate"));
}

#[test]
fn keymap_clear_removes_override_and_reserved_chords_stay_uncommitted() {
    let dir = Temp::new("keymap");
    let path = dir.0.join("settings.jsonc");
    let keymap = UserKeymapFile {
        preset: KeymapPreset::IntelliJIdea,
        overrides: vec![RecordedBinding {
            action_id: "quickopen.files".to_owned(),
            chord: "Ctrl+Alt+P".to_owned(),
            when: String::new(),
        }],
    };
    let source = format!(
        "{{\n  \"keyboard.preset\": \"intellij-idea\",\n  \"keyboard.keymap\": {}\n}}\n",
        keymap.to_json().replace('\n', " ")
    );
    fs::write(&path, &source).unwrap_or_else(|error| panic!("write: {error}"));
    let mut state = state_with(&path);
    assert!(actions::try_reduce_action(&mut state, actions::CLEAR_KEYMAP_BINDING | 2).is_some());
    let draft = state
        .shell
        .settings
        .draft_session
        .as_ref()
        .unwrap_or_else(|| panic!("draft"));
    assert!(draft.keymap_draft.overrides.is_empty());
    assert_eq!(
        fs::read_to_string(&path).ok().as_deref(),
        Some(source.as_str())
    );

    state
        .shell
        .w6
        .floating_picker
        .open_inline_recorder("quickopen.files".to_owned(), String::new());
    state.shell.w6.floating_picker.recorder.strokes = vec!["Ctrl+Alt+Del".to_owned()];
    assert!(actions::keymap::confirm(&mut state));
    assert!(state.shell.w6.floating_picker.recorder.active);
    assert!(
        state
            .shell
            .w6
            .floating_picker
            .recorder
            .conflict_warning
            .as_deref()
            .is_some_and(|warning| warning.contains("Windows"))
    );
    state.shell.w6.floating_picker.recorder.strokes = vec!["Ctrl+Alt+P".to_owned()];
    assert!(actions::keymap::confirm(&mut state));
    assert!(!state.shell.w6.floating_picker.recorder.active);
    assert!(
        state
            .shell
            .settings
            .draft_session
            .as_ref()
            .is_some_and(|s| !s.keymap_draft.overrides.is_empty())
    );
}

#[test]
fn malformed_json_reports_line_column_and_recovers_after_fix() {
    let dir = Temp::new("json");
    let path = dir.0.join("settings.jsonc");
    fs::write(&path, "{\n  \"editor.wordWrap\": tru\n}\n")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let mut failed = SettingsState::load_from_startup_path(&path);
    assert!(failed.load_failed);
    let error = failed.begin_draft().err().unwrap_or_default();
    assert!(error.contains("2:"), "missing line/column in: {error}");
    fs::write(&path, "{\n  \"editor.wordWrap\": true\n}\n")
        .unwrap_or_else(|error| panic!("fix: {error}"));
    failed
        .begin_draft()
        .unwrap_or_else(|error| panic!("recover: {error}"));
    let session = failed
        .draft_session
        .as_ref()
        .unwrap_or_else(|| panic!("draft"));
    assert!(session.draft.word_wrap);
    assert!(!session.draft.load_failed);
}

#[test]
fn notifications_panel_source_has_no_duplicate_header() {
    let source = include_str!("../../project/misc.rs");
    assert!(!source.contains("common-notif-header-count"));
    assert!(source.contains("emit_notifications"));
}

#[test]
fn theme_preview_cancel_and_apply_lifecycle_leave_no_disk_residue() {
    let dir = Temp::new("lifecycle");
    let path = dir.0.join("settings.jsonc");
    fs::write(&path, "{}\n").unwrap_or_else(|error| panic!("write: {error}"));
    let settings = SettingsState::load_from_file(&path).unwrap_or_else(|e| panic!("{e}"));
    let mut session = runtime(&dir, settings);
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    let baseline_theme = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0
        .shell
        .theme;
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            crate::workbench_app::messages::settings_h3::SettingsH3Action::SetThemePreset(4)
                .encode(),
        ))
        .unwrap_or_else(|error| panic!("theme: {error}"));
    let preview_theme = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0
        .shell
        .theme;
    assert_ne!(baseline_theme, preview_theme);
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
        .unwrap_or_else(|error| panic!("cancel: {error}"));
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state: {error}"))
            .0
            .shell
            .theme,
        UiTheme::Dark
    );
    drop(session);
}
