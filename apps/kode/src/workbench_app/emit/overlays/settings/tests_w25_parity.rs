// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 25 parity tests for Settings live search, keyboard editing, history bounds, and Apply/Cancel/OK.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::kernel::Slot;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use super::schema::{SettingsNavigation, SettingsPageId, setting_row_matches};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::input::handle_platform_event;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::{SettingsH3Action, settings_draft as actions};
use crate::workbench_app::shell_state::SettingsState;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
const MOD_CONTROL: u16 = 2;
const VK_BACK: u32 = 0x08;
const VK_ESCAPE: u32 = 0x1B;
const VK_A: u32 = 0x41;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-w25-set-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open_session(
    dir: &TempDir,
    initial_jsonc: &str,
) -> (PathBuf, crate::fixture::WorkbenchSession<HeadlessHost>) {
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, initial_jsonc).unwrap_or_else(|e| panic!("write: {e}"));
    let settings = SettingsState::load_from_startup_path(&settings_path);
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open settings: {e}"));
    (settings_path, session)
}

fn has_slot(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> bool {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[])
        .iter()
        .any(|slot| slot.key == key)
}

fn slot_enabled(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> bool {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[])
        .iter()
        .any(|slot| slot.key == key && slot.binding != Slot::NONE_INDEX)
}

fn key_down(vk: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key: vk,
        pressed: true,
        modifiers,
    }
}

fn text_input(text: &str) -> PlatformEvent {
    PlatformEvent::TextInput {
        window: WindowId::INVALID,
        text: text.to_owned(),
        from_ime: false,
    }
}

#[test]
fn search_filters_sidebar_categories_and_right_pane_rows_with_empty_state() {
    // Filter by canonical JSONC key (case-insensitive) for Word Wrap.
    let key_query = "EDITOR.WORDWRAP";
    assert!(SettingsPageId::EditorGeneral.matches(key_query));
    assert!(!SettingsPageId::AppearanceGeneral.matches(key_query));
    assert!(!SettingsPageId::ToolsTerminal.matches(key_query));

    // Only Word Wrap row matches on EditorGeneral; Auto Save and Line Numbers are filtered out.
    assert!(setting_row_matches(
        key_query,
        &tr("common-settings-wrap-title"),
        &tr("common-settings-wrap-desc"),
        "editor.wordWrap",
    ));
    assert!(!setting_row_matches(
        key_query,
        &tr("common-settings-autosave-title"),
        &tr("common-settings-autosave-desc"),
        "files.autoSave",
    ));
    assert!(!setting_row_matches(
        key_query,
        &tr("common-settings-linenum-title"),
        &tr("common-settings-linenum-desc"),
        "editor.lineNumbers",
    ));

    // Canonical keys across other pages also resolve case-insensitively.
    assert!(SettingsPageId::AppearanceGeneral.matches("WORKBENCH.UISCALE"));
    assert!(SettingsPageId::VersionControlGit.matches("git.allowrepositoryhooks"));
    assert!(SettingsPageId::ToolsTerminal.matches("TERMINAL.SHELL"));

    // Unmatched query hides every category and triggers the right-pane empty state.
    let missing = "zzz_no_such_setting_xyz";
    assert!(SettingsPageId::ALL.into_iter().all(|p| !p.matches(missing)));

    // Verify rendered empty search box uses dim placeholder and shows no clear button.
    let dir = TempDir::new("search-empty");
    let (_, session) = open_session(&dir, "{}\n");
    let search_box = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(1)
        .child(100);
    assert!(has_slot(&session, search_box));
    assert!(!has_slot(&session, search_box.child(3)));
}

#[test]
fn search_supports_ctrl_a_replace_backspace_and_two_step_escape() {
    let dir = TempDir::new("search-keys");
    let (_, session) = open_session(&dir, "{\n  \"editor.wordWrap\": false\n}\n");
    let mut state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .clone();
    state.shell.settings.search_focused = true;

    assert!(handle_platform_event(&mut state, &text_input("wrap")));
    assert_eq!(state.shell.settings.search_query, "wrap");

    // Ctrl+A selects all; suppressed trailing 'a' does not overwrite query; typing replaces it.
    assert!(handle_platform_event(&mut state, &key_down(VK_A, MOD_CONTROL)));
    assert!(state.shell.settings.search_select_all);
    assert!(handle_platform_event(&mut state, &text_input("a")));
    assert_eq!(state.shell.settings.search_query, "wrap");
    assert!(handle_platform_event(&mut state, &text_input("font")));
    assert_eq!(state.shell.settings.search_query, "font");
    assert!(!state.shell.settings.search_select_all);

    // Ctrl+A followed by Backspace clears the entire query.
    assert!(handle_platform_event(&mut state, &key_down(VK_A, MOD_CONTROL)));
    assert!(handle_platform_event(&mut state, &key_down(VK_BACK, 0)));
    assert!(state.shell.settings.search_query.is_empty());

    // First Escape clears filter while keeping Settings and pending edits; second Escape closes.
    assert!(handle_platform_event(&mut state, &text_input("theme")));
    let session_draft = state
        .shell
        .settings
        .draft_session
        .as_mut()
        .unwrap_or_else(|| panic!("draft"));
    session_draft
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|e| panic!("edit: {e}"));
    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(state.shell.settings_open);
    assert!(state.shell.settings.search_query.is_empty());
    assert!(state.shell.settings.settings_view().word_wrap);

    assert!(handle_platform_event(&mut state, &key_down(VK_ESCAPE, 0)));
    assert!(!state.shell.settings_open);
    assert!(!state.shell.settings.word_wrap);
}

#[test]
fn history_stack_deduplicates_truncates_bounds_and_disables_arrows() {
    let mut nav = SettingsNavigation::default();
    nav.select(SettingsPageId::AppearanceGeneral);
    assert_eq!(nav.history.len(), 1);
    nav.select(SettingsPageId::EditorGeneral);
    nav.select(SettingsPageId::EditorGeneral);
    assert_eq!(nav.history.len(), 2);

    // Fill beyond MAX_HISTORY alternating between two pages.
    for i in 0..(SettingsNavigation::MAX_HISTORY + 12) {
        let page = if i % 2 == 0 {
            SettingsPageId::ToolsTerminal
        } else {
            SettingsPageId::VersionControlGit
        };
        nav.select(page);
    }
    assert_eq!(nav.history.len(), SettingsNavigation::MAX_HISTORY);
    assert_eq!(nav.cursor, SettingsNavigation::MAX_HISTORY - 1);

    // Forward button is disabled at head; Back moves cursor and enables Forward.
    let dir = TempDir::new("history-btns");
    let (_, mut session) = open_session(&dir, "{}\n");
    let hdr_btns = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(1)
        .child(2);
    let back_btn = hdr_btns.child(1);
    let fwd_btn = hdr_btns.child(2);
    assert!(!slot_enabled(&session, back_btn));
    assert!(!slot_enabled(&session, fwd_btn));

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::EditorGeneral as u64,
        ))
        .unwrap_or_else(|e| panic!("select: {e}"));
    assert!(slot_enabled(&session, back_btn));
    assert!(!slot_enabled(&session, fwd_btn));

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::BACK))
        .unwrap_or_else(|e| panic!("back: {e}"));
    assert!(!slot_enabled(&session, back_btn));
    assert!(slot_enabled(&session, fwd_btn));

    // New navigation truncates the forward stack cleanly.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            actions::SELECT_PAGE | SettingsPageId::ToolsTerminal as u64,
        ))
        .unwrap_or_else(|e| panic!("select terminal: {e}"));
    assert!(slot_enabled(&session, back_btn));
    assert!(!slot_enabled(&session, fwd_btn));
}

fn assert_cancel_reverts(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    path: &std::path::Path,
    apply_btn: NodeKey,
    baseline_theme: crate::workbench_app::theme::UiTheme,
) {
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            SettingsH3Action::SetThemePreset(6).encode(),
        ))
        .unwrap_or_else(|e| panic!("theme preview: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|e| panic!("toggle wrap: {e}"));
    assert!(slot_enabled(session, apply_btn));
    assert_ne!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .theme,
        baseline_theme
    );

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
        .unwrap_or_else(|e| panic!("cancel: {e}"));
    let st = &session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0;
    assert!(!st.shell.settings_open);
    assert_eq!(st.shell.theme, baseline_theme);
    assert!(!st.shell.settings.word_wrap);
    assert!(fs::read_to_string(path).is_ok_and(|s| s.contains("\"editor.wordWrap\": false")));
}

#[test]
fn ok_apply_cancel_manage_dirty_disk_persistence_and_live_restore() {
    let dir = TempDir::new("footer-lifecycle");
    let (path, mut session) = open_session(&dir, "{\n  \"editor.wordWrap\": false\n}\n");
    let apply_btn = NodeKey::from_str("kode/settings/card").child(3).child(5);
    assert!(!slot_enabled(&session, apply_btn));

    let baseline_theme = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .shell
        .theme;
    assert_cancel_reverts(&mut session, &path, apply_btn, baseline_theme);

    // Reopen, edit, Apply keeps modal open & disables Apply; edit again, OK persists & closes.
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("reopen: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|e| panic!("wrap: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY))
        .unwrap_or_else(|e| panic!("apply: {e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .settings_open
    );
    assert!(!slot_enabled(&session, apply_btn));
    assert!(SettingsState::load_from_file(&path).is_ok_and(|s| s.word_wrap));

    session
        .dispatch_message(WorkbenchMsg::SettingsToggleLineNumbers)
        .unwrap_or_else(|e| panic!("line numbers: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::OK))
        .unwrap_or_else(|e| panic!("ok: {e}"));
    assert!(
        !session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .settings_open
    );
    assert!(SettingsState::load_from_file(&path).is_ok_and(|s| s.word_wrap && !s.line_numbers));
}
