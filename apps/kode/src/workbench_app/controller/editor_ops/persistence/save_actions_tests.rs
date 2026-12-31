// @author kongweiguang
#![deny(unsafe_code)]

//! Unit and real-temp-file integration tests for save-time whitespace trimming,
//! final-newline insertion, caret clamping, settings round-trip, and UI emission.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_buffer::LineEnding;
use kode_core::workbench::config::{SettingDefault, SettingKind, load_layered_config, setting_spec};
use kode_core::workbench::ConfigTier5;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use super::save_actions::{
    SaveActionsPolicy, map_caret_after_save_normalization, normalize_text_for_save,
};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::overlays::settings::schema::SettingsPageId;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::settings_draft as draft_actions;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-w53-save-{tag}-{}-{seq}", std::process::id()));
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

#[test]
fn normalize_lf_crlf_empty_and_clean_inputs_preserve_line_endings() {
    let both = SaveActionsPolicy {
        trim_trailing_whitespace: true,
        insert_final_newline: true,
    };
    assert_eq!(
        normalize_text_for_save("a  \t\nb \t", LineEnding::Lf, both).as_deref(),
        Some("a\nb\n")
    );
    assert_eq!(
        normalize_text_for_save("a  \t\r\nb \t", LineEnding::CrLf, both).as_deref(),
        Some("a\r\nb\r\n")
    );
    assert_eq!(
        normalize_text_for_save("single", LineEnding::CrLf, both).as_deref(),
        Some("single\r\n")
    );
    // Empty and already-clean files must return None (zero mutation).
    assert_eq!(normalize_text_for_save("", LineEnding::Lf, both), None);
    assert_eq!(normalize_text_for_save("", LineEnding::CrLf, both), None);
    assert_eq!(
        normalize_text_for_save("clean\nline\n", LineEnding::Lf, both),
        None
    );
    assert_eq!(
        normalize_text_for_save("clean\r\nline\r\n", LineEnding::CrLf, both),
        None
    );
    // Whitespace-only document trims to empty without inserting a spurious newline.
    assert_eq!(
        normalize_text_for_save("   \t", LineEnding::Lf, both).as_deref(),
        Some("")
    );
}

#[test]
fn caret_mapping_clamps_inside_trailing_ws_and_tracks_later_lines() {
    let before = "hello   \n中文  ";
    let after = "hello\n中文\n";
    // Caret inside trailing spaces on line 1 clamps to end of "hello".
    assert_eq!(
        map_caret_after_save_normalization(before, after, 7, true),
        5
    );
    // Caret after the first CJK char on line 2 stays at the same position.
    let after_first_cjk = "hello   \n中".len();
    assert_eq!(
        map_caret_after_save_normalization(before, after, after_first_cjk, true),
        "hello\n中".len()
    );
    // CRLF caret inside trailing spaces clamps before \r\n.
    let crlf_before = "abc  \r\ndef";
    let crlf_after = "abc\r\ndef\r\n";
    assert_eq!(
        map_caret_after_save_normalization(crlf_before, crlf_after, 4, true),
        3
    );
    assert_eq!(
        map_caret_after_save_normalization(crlf_before, crlf_after, 8, true),
        6
    );
    // Final newline only keeps EOF caret cleanly before inserted newline.
    assert_eq!(
        map_caret_after_save_normalization("abc", "abc\n", 3, false),
        3
    );
}

#[test]
fn save_active_normalizes_lf_and_crlf_files_and_supports_clean_undo() {
    let dir = TempDir::new("save-active");
    fs::write(dir.0.join("lf.txt"), "one  \t\ntwo   ").unwrap_or_else(|e| panic!("{e}"));
    fs::write(dir.0.join("crlf.txt"), "alpha \t\r\nbeta  ").unwrap_or_else(|e| panic!("{e}"));
    fs::write(dir.0.join("empty.txt"), "").unwrap_or_else(|e| panic!("{e}"));
    fs::write(dir.0.join("clean.txt"), "ok\nline\n").unwrap_or_else(|e| panic!("{e}"));

    let mut wb = KodeWorkbench::new(&dir.0).unwrap_or_else(|e| panic!("{e}"));
    wb.set_save_actions_policy(SaveActionsPolicy {
        trim_trailing_whitespace: true,
        insert_final_newline: true,
    });

    // LF file: trim trailing spaces/tabs, add LF, clamp caret, undo restores pre-save text.
    wb.open_file("lf.txt").unwrap_or_else(|e| panic!("{e}"));
    wb.place_cursor_at_byte(5, false);
    let _ = wb.save_active().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        fs::read_to_string(dir.0.join("lf.txt")).unwrap_or_default(),
        "one\ntwo\n"
    );
    assert_eq!(wb.active_buffer_text().unwrap_or_default(), "one\ntwo\n");
    assert!(!wb.active_buffer().is_some_and(|b| b.is_dirty()));
    assert_eq!(wb.active_view_state().offset, 3);
    assert!(wb.undo_active().unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(
        wb.active_buffer_text().unwrap_or_default(),
        "one  \t\ntwo   "
    );

    // CRLF file: preserves CRLF endings across trim + final newline.
    wb.open_file("crlf.txt").unwrap_or_else(|e| panic!("{e}"));
    let _ = wb.save_active().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        fs::read_to_string(dir.0.join("crlf.txt")).unwrap_or_default(),
        "alpha\r\nbeta\r\n"
    );

    // Empty file stays empty with unchanged revision.
    wb.open_file("empty.txt").unwrap_or_else(|e| panic!("{e}"));
    let empty_rev = wb.active_buffer().map(|b| b.revision());
    let _ = wb.save_active().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.active_buffer().map(|b| b.revision()), empty_rev);
    assert_eq!(
        fs::read_to_string(dir.0.join("empty.txt")).unwrap_or_default(),
        ""
    );

    // Already-clean file performs zero buffer mutation (revision unchanged).
    wb.open_file("clean.txt").unwrap_or_else(|e| panic!("{e}"));
    let clean_rev = wb.active_buffer().map(|b| b.revision());
    let _ = wb.save_active().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(wb.active_buffer().map(|b| b.revision()), clean_rev);
}

#[test]
fn save_all_normalizes_active_and_background_dirty_documents() {
    let dir = TempDir::new("save-all");
    fs::write(dir.0.join("first.rs"), "fn a() {}   ").unwrap_or_else(|e| panic!("{e}"));
    fs::write(dir.0.join("second.rs"), "fn b() {}\t\r\nlet x = 1;  ")
        .unwrap_or_else(|e| panic!("{e}"));

    let mut wb = KodeWorkbench::new(&dir.0).unwrap_or_else(|e| panic!("{e}"));
    wb.set_save_actions_policy(SaveActionsPolicy {
        trim_trailing_whitespace: true,
        insert_final_newline: true,
    });

    wb.open_file("first.rs").unwrap_or_else(|e| panic!("{e}"));
    wb.edit_active(kode_buffer::ByteOffset(0), kode_buffer::ByteOffset(0), " ")
        .unwrap_or_else(|e| panic!("{e}"));
    wb.open_file("second.rs").unwrap_or_else(|e| panic!("{e}"));
    wb.edit_active(kode_buffer::ByteOffset(0), kode_buffer::ByteOffset(0), " ")
        .unwrap_or_else(|e| panic!("{e}"));

    let saved = wb
        .save_dirty_file_backed_documents()
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved, 2);
    assert_eq!(
        fs::read_to_string(dir.0.join("first.rs")).unwrap_or_default(),
        " fn a() {}\n"
    );
    assert_eq!(
        fs::read_to_string(dir.0.join("second.rs")).unwrap_or_default(),
        " fn b() {}\r\nlet x = 1;\r\n"
    );
}

#[test]
fn schema_validates_save_action_specs_and_layered_jsonc() {
    let trim_spec = setting_spec("editor.trimTrailingWhitespaceOnSave")
        .unwrap_or_else(|| panic!("missing trimTrailingWhitespaceOnSave spec"));
    assert_eq!(trim_spec.kind, SettingKind::Bool);
    assert_eq!(trim_spec.default, SettingDefault::Bool(false));
    let nl_spec = setting_spec("editor.insertFinalNewline")
        .unwrap_or_else(|| panic!("missing insertFinalNewline spec"));
    assert_eq!(nl_spec.kind, SettingKind::Bool);
    assert_eq!(nl_spec.default, SettingDefault::Bool(false));

    let layered = load_layered_config(&[(
        ConfigTier5::Global,
        "settings.jsonc",
        "{\n  \"editor.trimTrailingWhitespaceOnSave\": true,\n  \"editor.insertFinalNewline\": true\n}\n",
    )]);
    assert!(layered.problems.is_empty(), "{:?}", layered.problems);
    assert_eq!(
        layered
            .effective
            .get_bool("editor.trimTrailingWhitespaceOnSave"),
        Some(true)
    );
    assert_eq!(
        layered.effective.get_bool("editor.insertFinalNewline"),
        Some(true)
    );
}

#[test]
fn editor_general_ui_emits_and_persists_save_action_toggles() {
    let dir = TempDir::new("settings-ui");
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, "{\n  // keep comment\n}\n").unwrap_or_else(|e| panic!("{e}"));
    let settings = SettingsState::load_from_file(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(!settings.trim_trailing_whitespace_on_save);
    assert!(!settings.insert_final_newline);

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
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            draft_actions::SELECT_PAGE | SettingsPageId::EditorGeneral as u64,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("{e}"));

    let body = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(3);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == body.child(18)));
    assert!(slots.iter().any(|s| s.key == body.child(19)));
    assert!(SettingsPageId::EditorGeneral.matches("editor.trimTrailingWhitespaceOnSave"));
    assert!(SettingsPageId::EditorGeneral.matches("editor.insertFinalNewline"));

    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            draft_actions::TOGGLE_TRIM_TRAILING_WHITESPACE_ON_SAVE,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(
            draft_actions::TOGGLE_INSERT_FINAL_NEWLINE,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(draft_actions::OK))
        .unwrap_or_else(|e| panic!("{e}"));

    let persisted = fs::read_to_string(&settings_path).unwrap_or_default();
    assert!(persisted.contains("// keep comment"));
    assert!(persisted.contains("\"editor.trimTrailingWhitespaceOnSave\": true"));
    assert!(persisted.contains("\"editor.insertFinalNewline\": true"));

    let reloaded = SettingsState::load_from_file(&settings_path).unwrap_or_else(|e| panic!("{e}"));
    assert!(reloaded.trim_trailing_whitespace_on_save);
    assert!(reloaded.insert_final_newline);

    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    let policy = state.0.controller.borrow().save_actions_policy();
    assert!(policy.trim_trailing_whitespace);
    assert!(policy.insert_final_newline);
}
