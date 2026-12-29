// @author kongweiguang
#![deny(unsafe_code)]

use super::{SettingsDraftSession, SettingsThemePreview};
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::UiTheme;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct Fixture(PathBuf);

impl Fixture {
    /// Uses a unique directory so tests never read or modify the user's preferences.
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("kode-draft-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("fixture: {error}"));
        Self(path)
    }

    fn path(&self) -> PathBuf {
        self.0.join("settings.jsonc")
    }

    fn session(&self) -> SettingsDraftSession {
        let settings = SettingsState::load_from_file(&self.path())
            .unwrap_or_else(|error| panic!("load settings: {error}"));
        SettingsDraftSession::open(&settings).unwrap_or_else(|error| panic!("open: {error}"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Creating a missing editor target keeps pending edits dirty without a false disk conflict.
#[test]
fn creating_editor_file_retains_pending_draft_baseline() {
    let fixture = Fixture::new();
    let settings = SettingsState::default().with_file_path(fixture.path());
    let mut session =
        SettingsDraftSession::open(&settings).unwrap_or_else(|error| panic!("open: {error}"));
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    session
        .ensure_editor_file()
        .unwrap_or_else(|error| panic!("create: {error}"));
    assert!(session.is_dirty());
    assert!(SettingsState::load_from_file(&fixture.path()).is_ok_and(|saved| !saved.word_wrap));
    assert!(session.apply());
    assert!(session.disk_conflict_state.is_none());
    assert!(SettingsState::load_from_file(&fixture.path()).is_ok_and(|saved| saved.word_wrap));
}

/// Recorded shortcuts share the JSONC transaction and survive a settings reload.
#[test]
fn keymap_binding_round_trips_and_cancel_preserves_applied_value() {
    use crate::workbench_app::picker::{RecordedBinding, UserKeymapFile};
    let fixture = Fixture::new();
    std::fs::write(fixture.path(), "{\n // shortcuts\n}\n")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let mut session = fixture.session();
    let mut keymap = UserKeymapFile::default();
    keymap.upsert_override(RecordedBinding {
        action_id: "quickopen.files".to_owned(),
        chord: "Ctrl+Alt+P".to_owned(),
        when: String::new(),
    });
    session
        .update_keymap(keymap.clone())
        .unwrap_or_else(|error| panic!("edit: {error}"));
    assert!(session.is_dirty());
    assert!(session.apply());
    let reloaded = SettingsState::load_from_file(&fixture.path())
        .unwrap_or_else(|error| panic!("load: {error}"));
    assert_eq!(reloaded.stored_keymap(&UserKeymapFile::default()), keymap);
    session
        .update_keymap(UserKeymapFile::default())
        .unwrap_or_else(|error| panic!("reset: {error}"));
    session.cancel();
    assert!(!session.is_dirty());
    assert_eq!(session.keymap_draft, keymap);
    assert_eq!(
        session
            .persisted_baseline
            .stored_keymap(&UserKeymapFile::default()),
        keymap
    );
}

/// Repository hooks remain opt-in when settings are edited, applied, and reloaded.
#[test]
fn repository_hooks_preference_round_trips_without_changing_the_default() {
    let fixture = Fixture::new();
    let source = "{\n // preserved\n \"git.autoRefresh\": true\n}\n";
    std::fs::write(fixture.path(), source).unwrap_or_else(|error| panic!("write: {error}"));
    let mut session = fixture.session();
    assert!(!session.draft.git_allow_repository_hooks);
    session
        .edit("git.allowRepositoryHooks", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    assert!(session.draft.git_allow_repository_hooks && session.is_dirty());
    assert_eq!(
        std::fs::read_to_string(fixture.path()).ok().as_deref(),
        Some(source)
    );
    assert!(session.apply());
    let reloaded = SettingsState::load_from_file(&fixture.path())
        .unwrap_or_else(|error| panic!("load: {error}"));
    assert!(reloaded.git_allow_repository_hooks);
    assert!(reloaded.jsonc_source.contains("// preserved"));
}

/// Edits remain in memory until Apply, and Cancel retains an earlier applied change.
#[test]
fn draft_apply_and_cancel_preserve_comments_and_baseline() {
    let fixture = Fixture::new();
    let original = "{\n  // keep this comment\n  \"editor.wordWrap\": false\n}\n";
    std::fs::write(fixture.path(), original).unwrap_or_else(|error| panic!("write: {error}"));
    let mut session = fixture.session();
    let baseline_hash = session.persisted_baseline_hash;
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    assert!(session.is_dirty());
    assert_eq!(
        std::fs::read_to_string(fixture.path()).ok().as_deref(),
        Some(original)
    );
    session.live_preview_override = Some(SettingsThemePreview {
        theme: UiTheme::Light,
        preset: "kode-light".into(),
    });
    session.cancel();
    assert!(!session.is_dirty());
    assert!(session.live_preview_override.is_none());
    assert!(!session.draft.word_wrap);
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    assert!(session.apply());
    assert!(!session.is_dirty());
    assert_ne!(session.persisted_baseline_hash, baseline_hash);
    assert!(
        std::fs::read_to_string(fixture.path()).is_ok_and(|s| s.contains("// keep this comment"))
    );
    session
        .edit("editor.lineNumbers", "false")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    session.cancel();
    assert!(session.draft.word_wrap);
    assert!(session.draft.line_numbers);
    assert!(SettingsState::load_from_file(&fixture.path()).is_ok_and(|s| s.word_wrap));
}

/// Conflict handling never replaces disk content until the user explicitly selects overwrite.
#[test]
fn external_change_supports_keep_editing_reload_and_backed_up_overwrite() {
    let fixture = Fixture::new();
    std::fs::write(fixture.path(), "{\"editor.wordWrap\":false}")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let mut session = fixture.session();
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    let external = b"{\n // external\n \"editor.tabSize\": 2\n}";
    std::fs::write(fixture.path(), external).unwrap_or_else(|error| panic!("external: {error}"));
    assert!(!session.apply());
    assert_eq!(
        session
            .disk_conflict_state
            .as_ref()
            .and_then(|c| c.external_bytes.as_deref()),
        Some(external.as_slice())
    );
    assert!(session.draft.word_wrap);
    assert_eq!(
        std::fs::read(fixture.path()).ok().as_deref(),
        Some(external.as_slice())
    );
    session.keep_editing();
    assert!(session.disk_conflict_state.is_none());
    assert!(!session.apply());
    assert!(session.reload_disk());
    assert_eq!(session.draft.tab_size, 2);
    assert!(!session.is_dirty());
    assert!(session.disk_conflict_state.is_none());
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    let external_again = b"{\"editor.tabSize\":8}";
    std::fs::write(fixture.path(), external_again)
        .unwrap_or_else(|error| panic!("external: {error}"));
    assert!(!session.apply());
    assert!(session.overwrite());
    assert!(!session.is_dirty());
    let backups: Vec<_> = std::fs::read_dir(&fixture.0)
        .unwrap_or_else(|error| panic!("list: {error}"))
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".conflict.jsonc")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        std::fs::read(backups[0].path()).ok().as_deref(),
        Some(external_again.as_slice())
    );
    assert!(
        SettingsState::load_from_file(&fixture.path())
            .is_ok_and(|s| s.word_wrap && s.tab_size == 2)
    );
}

/// Returning a preference to its original effective default disables Apply again.
#[test]
fn editing_back_to_the_baseline_clears_dirty_state() {
    let fixture = Fixture::new();
    std::fs::write(fixture.path(), "{}\n").unwrap_or_else(|error| panic!("write: {error}"));
    let mut session = fixture.session();
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    assert!(session.is_dirty());
    session
        .edit("editor.wordWrap", "false")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    assert!(!session.is_dirty());
    assert_eq!(
        std::fs::read_to_string(fixture.path()).ok().as_deref(),
        Some("{}\n")
    );
}

/// Two sessions cannot silently overwrite each other even when changing different fields.
#[test]
fn concurrent_sessions_detect_a_stale_baseline() {
    let fixture = Fixture::new();
    std::fs::write(fixture.path(), "{}\n").unwrap_or_else(|error| panic!("write: {error}"));
    let mut first = fixture.session();
    let mut second = fixture.session();
    first
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("first: {error}"));
    second
        .edit("editor.tabSize", "2")
        .unwrap_or_else(|error| panic!("second: {error}"));
    assert!(first.apply());
    let saved = std::fs::read(fixture.path()).unwrap_or_else(|error| panic!("read: {error}"));
    assert!(!second.apply());
    assert!(second.disk_conflict_state.is_some());
    assert_eq!(
        std::fs::read(fixture.path()).ok().as_deref(),
        Some(saved.as_slice())
    );
    assert_eq!(second.draft.tab_size, 2);
}

/// Invalid external bytes are never overwritten by Reload and remain available for a backup.
#[test]
fn malformed_external_file_survives_reload_and_can_be_backed_up_on_overwrite() {
    let fixture = Fixture::new();
    std::fs::write(fixture.path(), "{}\n").unwrap_or_else(|error| panic!("write: {error}"));
    let mut session = fixture.session();
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    let external = b"{invalid jsonc";
    std::fs::write(fixture.path(), external).unwrap_or_else(|error| panic!("external: {error}"));
    assert!(!session.apply());
    assert!(!session.reload_disk());
    assert!(session.error.is_some() && session.draft.word_wrap);
    assert_eq!(
        std::fs::read(fixture.path()).ok().as_deref(),
        Some(external.as_slice())
    );
    assert!(session.overwrite());
    let backup = std::fs::read_dir(&fixture.0)
        .unwrap_or_else(|error| panic!("list: {error}"))
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".conflict.jsonc")
        })
        .unwrap_or_else(|| panic!("missing backup"));
    assert_eq!(
        std::fs::read(backup.path()).ok().as_deref(),
        Some(external.as_slice())
    );
}

/// A second external edit after the warning requires another explicit decision.
#[test]
fn overwrite_rechecks_the_bytes_after_the_banner_was_shown() {
    let fixture = Fixture::new();
    std::fs::write(fixture.path(), "{}").unwrap_or_else(|error| panic!("write: {error}"));
    let mut session = fixture.session();
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    std::fs::write(fixture.path(), "{\"editor.tabSize\":2}")
        .unwrap_or_else(|error| panic!("write: {error}"));
    assert!(!session.apply());
    let latest = "{\"editor.tabSize\":8}";
    std::fs::write(fixture.path(), latest).unwrap_or_else(|error| panic!("write: {error}"));
    assert!(!session.overwrite());
    assert_eq!(
        std::fs::read_to_string(fixture.path()).ok().as_deref(),
        Some(latest)
    );
    assert!(session.draft.word_wrap);
}

/// An I/O failure is retained in the session and leaves edits available for retry.
#[test]
fn write_failure_keeps_the_draft_and_reports_error() {
    let fixture = Fixture::new();
    let parent = fixture.0.join("blocked");
    let settings = SettingsState::default().with_file_path(parent.join("settings.jsonc"));
    let mut session =
        SettingsDraftSession::open(&settings).unwrap_or_else(|error| panic!("open: {error}"));
    session
        .edit("editor.wordWrap", "true")
        .unwrap_or_else(|error| panic!("edit: {error}"));
    std::fs::write(&parent, "not a directory").unwrap_or_else(|error| panic!("block: {error}"));
    assert!(!session.apply());
    assert!(session.error.is_some());
    assert!(session.is_dirty());
    assert!(session.draft.word_wrap);
}
