// @author kongweiguang
#![deny(unsafe_code)]

//! Headless integration checks for Settings routes, draft publication, and recovery.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kpui::kernel::Slot;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

use crate::workbench_app::messages::{
    WorkbenchMsg,
    settings_h3::{SettingsH3Action, settings_draft as action},
};
use crate::workbench_app::shell_state::SettingsState;

static NEXT: AtomicU64 = AtomicU64::new(1);

/// Isolates every real file publication from other tests and the developer's settings.
fn temp_dir() -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("kode-workbench-settings-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap_or_else(|error| panic!("fixture: {error}"));
    path
}

/// Checks the real committed action binding, including the disabled state.
fn assert_apply_binding(app: &crate::fixture::WorkbenchSession<HeadlessHost>, enabled: bool) {
    let key = NodeKey::from_str("kode/settings/card").child(3).child(5);
    let slots = app
        .runtime
        .kernel()
        .committed_scope_slots(app.scopes.overlay)
        .unwrap_or(&[]);
    assert!(
        slots
            .iter()
            .any(|slot| slot.key == key && (slot.binding != Slot::NONE_INDEX) == enabled)
    );
}

/// Verifies the rendered Apply action and actual reducer behavior across two editing rounds.
#[test]
fn apply_then_cancel_keeps_the_committed_state_and_preview_rolls_back() {
    let dir = temp_dir();
    let path = dir.join("settings.jsonc");
    let source = "{\n // retained\n \"editor.wordWrap\": false\n}\n";
    std::fs::write(&path, source).unwrap_or_else(|error| panic!("write: {error}"));
    let settings =
        SettingsState::load_from_file(&path).unwrap_or_else(|error| panic!("load: {error}"));
    let mut app = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"));
    app.dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    assert_apply_binding(&app, false);
    app.dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|error| panic!("edit: {error}"));
    let state = &app
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0;
    assert!(!state.shell.settings.word_wrap);
    assert!(state.shell.settings.settings_view().word_wrap);
    assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some(source));
    assert_apply_binding(&app, true);
    app.dispatch_message(WorkbenchMsg::SettingsH3(action::APPLY))
        .unwrap_or_else(|error| panic!("apply: {error}"));
    let state = &app
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0;
    assert!(state.shell.settings_open && state.shell.settings.word_wrap);
    assert!(
        !state
            .shell
            .settings
            .draft_session
            .as_ref()
            .is_some_and(|s| s.is_dirty())
    );
    assert!(std::fs::read_to_string(&path).is_ok_and(|text| text.contains("// retained")));
    let applied_theme = state.shell.theme;
    app.dispatch_message(WorkbenchMsg::SettingsH3(
        SettingsH3Action::SetThemePreset(6).encode(),
    ))
    .unwrap_or_else(|error| panic!("theme: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|error| panic!("edit: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsH3(action::CANCEL))
        .unwrap_or_else(|error| panic!("cancel: {error}"));
    let state = &app
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0;
    assert!(!state.shell.settings_open);
    assert!(state.shell.settings.word_wrap);
    assert_eq!(state.shell.theme, applied_theme);
    assert!(SettingsState::load_from_file(&path).is_ok_and(|s| s.word_wrap));
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

/// Other modal routes must revoke a Settings preview before taking focus.
#[test]
fn superseding_settings_discards_preview_and_draft() {
    use crate::workbench_app::messages::chrome_layout::W10Msg;
    use crate::workbench_app::theme::UiTheme;

    let dir = temp_dir();
    let path = dir.join("settings.jsonc");
    let source = "{\"editor.wordWrap\":false}";
    std::fs::write(&path, source).unwrap_or_else(|error| panic!("write: {error}"));
    let settings =
        SettingsState::load_from_file(&path).unwrap_or_else(|error| panic!("load: {error}"));
    let mut app = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"));
    let routes = [
        (WorkbenchMsg::CloseOverlays, None),
        (
            WorkbenchMsg::W10(W10Msg::OpenShortcutsModal),
            Some(WorkbenchMsg::W10(W10Msg::CloseShortcutsModal)),
        ),
        (
            WorkbenchMsg::OpenQuickOpen(0),
            Some(WorkbenchMsg::CloseOverlays),
        ),
    ];
    for (dismiss, cleanup) in routes {
        app.dispatch_message(WorkbenchMsg::ToggleSettings)
            .unwrap_or_else(|error| panic!("open: {error}"));
        let baseline = app
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state: {error}"))
            .0
            .shell
            .theme;
        let preview = if baseline == UiTheme::Light {
            UiTheme::Dark
        } else {
            UiTheme::Light
        };
        app.dispatch_message(WorkbenchMsg::SetTheme(preview))
            .unwrap_or_else(|error| panic!("preview: {error}"));
        app.dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
            .unwrap_or_else(|error| panic!("edit: {error}"));
        assert_eq!(
            app.runtime
                .state()
                .unwrap_or_else(|error| panic!("state: {error}"))
                .0
                .shell
                .theme,
            preview
        );
        app.dispatch_message(dismiss)
            .unwrap_or_else(|error| panic!("dismiss: {error}"));
        let state = &app
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state: {error}"))
            .0;
        assert!(!state.shell.settings_open);
        assert!(state.shell.settings.draft_session.is_none());
        assert_eq!(state.shell.theme, baseline);
        assert!(!state.shell.settings.word_wrap);
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some(source));
        if let Some(cleanup) = cleanup {
            app.dispatch_message(cleanup)
                .unwrap_or_else(|error| panic!("cleanup: {error}"));
        }
    }
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

/// Open JSON targets only the active settings file and preserves a dirty draft.
#[test]
fn open_json_opens_external_settings_without_losing_dirty_draft() {
    let dir = temp_dir();
    let workspace = dir.join("workspace");
    let path = dir.join("user").join("settings.jsonc");
    std::fs::create_dir_all(&workspace).unwrap_or_else(|error| panic!("workspace: {error}"));
    std::fs::create_dir_all(path.parent().unwrap_or_else(|| panic!("parent")))
        .unwrap_or_else(|error| panic!("settings dir: {error}"));
    let source = "{\n // retained\n \"editor.wordWrap\": false\n}\n";
    std::fs::write(&path, source).unwrap_or_else(|error| panic!("settings: {error}"));
    let settings =
        SettingsState::load_from_file(&path).unwrap_or_else(|error| panic!("load: {error}"));
    let mut app = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &workspace,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"));
    assert!(
        app.controller
            .borrow_mut()
            .open_file(&path.to_string_lossy())
            .is_err()
    );
    app.dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|error| panic!("edit: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsH3(
        SettingsH3Action::OpenJson.encode(),
    ))
    .unwrap_or_else(|error| panic!("open json: {error}"));
    let state = &app
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0;
    assert!(state.shell.settings_open);
    assert!(state.shell.settings.settings_view().word_wrap);
    assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some(source));
    let controller = app.controller.borrow();
    let active = controller
        .active_tab()
        .unwrap_or_else(|| panic!("settings tab missing"));
    assert_eq!(
        active.buffer().metadata().path(),
        Some(
            std::fs::canonicalize(&path)
                .unwrap_or_else(|error| panic!("canonical: {error}"))
                .as_path()
        )
    );
    drop(controller);
    app.dispatch_message(WorkbenchMsg::SettingsH3(action::APPLY))
        .unwrap_or_else(|error| panic!("apply: {error}"));
    let state = &app
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0;
    assert!(state.shell.settings_open && state.shell.settings.word_wrap);
    assert!(
        state
            .shell
            .settings
            .draft_session
            .as_ref()
            .is_some_and(|draft| draft.error.is_none() && draft.disk_conflict_state.is_none())
    );
    assert!(
        std::fs::read_to_string(&path).is_ok_and(|text| text.contains("\"editor.wordWrap\": true"))
    );
    assert!(
        app.controller
            .borrow()
            .active_buffer_text()
            .is_ok_and(|text| text.contains("\"editor.wordWrap\": true"))
    );
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

/// Opening a clean, absent settings file initializes defaults without overwriting a concurrent writer.
#[test]
fn open_json_creates_absent_external_settings_and_closes_clean_dialog() {
    let dir = temp_dir();
    let workspace = dir.join("workspace");
    let path = dir.join("user").join("settings.jsonc");
    std::fs::create_dir_all(&workspace).unwrap_or_else(|error| panic!("workspace: {error}"));
    let settings = SettingsState::default().with_file_path(path.clone());
    let mut app = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &workspace,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"));
    app.dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsH3(
        SettingsH3Action::OpenJson.encode(),
    ))
    .unwrap_or_else(|error| panic!("open json: {error}"));
    assert!(path.is_file());
    assert!(
        !app.runtime
            .state()
            .unwrap_or_else(|error| panic!("state: {error}"))
            .0
            .shell
            .settings_open
    );
    assert_eq!(
        app.controller.borrow().active_tab().and_then(|tab| tab
            .buffer()
            .metadata()
            .path()
            .map(std::path::Path::to_path_buf)),
        std::fs::canonicalize(&path).ok()
    );
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

/// Reads the running preset separately from the pending settings draft.
fn applied_preset(
    app: &crate::fixture::WorkbenchSession<HeadlessHost>,
) -> crate::workbench_app::picker::KeymapPreset {
    app.runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0
        .shell
        .w6
        .keymap_preset
}

/// Keymap changes are persisted only on Apply and hydrate the next workbench session.
#[test]
fn keymap_preset_apply_cancel_and_restart_round_trip() {
    use crate::workbench_app::messages::chrome_layout::W10Msg;
    use crate::workbench_app::picker::KeymapPreset;
    let dir = temp_dir();
    let path = dir.join("settings.jsonc");
    let source = "{\n // keymap fixture\n \"editor.wordWrap\": false\n}\n";
    std::fs::write(&path, source).unwrap_or_else(|error| panic!("write: {error}"));
    let settings =
        SettingsState::load_from_file(&path).unwrap_or_else(|error| panic!("load: {error}"));
    let mut app = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"));
    app.dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    app.dispatch_message(WorkbenchMsg::W10(W10Msg::SelectKeymapPreset(1)))
        .unwrap_or_else(|error| panic!("select: {error}"));
    let state = &app
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0;
    assert_eq!(state.shell.w6.keymap_preset, KeymapPreset::IntelliJIdea);
    assert_eq!(
        state
            .shell
            .settings
            .draft_session
            .as_ref()
            .unwrap_or_else(|| panic!("draft"))
            .keymap_draft
            .preset,
        KeymapPreset::VsCode
    );
    assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some(source));
    app.dispatch_message(WorkbenchMsg::SettingsH3(action::CANCEL))
        .unwrap_or_else(|error| panic!("cancel: {error}"));
    assert_eq!(applied_preset(&app), KeymapPreset::IntelliJIdea);
    app.dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    app.dispatch_message(WorkbenchMsg::W10(W10Msg::SelectKeymapPreset(1)))
        .unwrap_or_else(|error| panic!("select: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsH3(action::APPLY))
        .unwrap_or_else(|error| panic!("apply: {error}"));
    assert_eq!(applied_preset(&app), KeymapPreset::VsCode);
    assert!(std::fs::read_to_string(&path).is_ok_and(
        |text| text.contains("// keymap fixture") && text.contains("\"keyboard.keymap\"")
    ));
    drop(app);
    let settings =
        SettingsState::load_from_file(&path).unwrap_or_else(|error| panic!("reload: {error}"));
    let app = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("restart: {error}"));
    assert_eq!(applied_preset(&app), KeymapPreset::VsCode);
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}

/// A failed OK remains visible and a conflict cannot replace a newer on-disk document.
#[test]
fn conflict_and_io_failure_never_close_the_dialog() {
    let dir = temp_dir();
    let path = dir.join("settings.jsonc");
    std::fs::write(&path, "{\"editor.wordWrap\":false}")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let settings =
        SettingsState::load_from_file(&path).unwrap_or_else(|error| panic!("load: {error}"));
    let mut app = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"));
    app.dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|error| panic!("edit: {error}"));
    let external = "{\"editor.tabSize\":2}";
    std::fs::write(&path, external).unwrap_or_else(|error| panic!("external: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsH3(action::OK))
        .unwrap_or_else(|error| panic!("ok: {error}"));
    let state = &app
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0;
    assert!(state.shell.settings_open);
    let draft = state
        .shell
        .settings
        .draft_session
        .as_ref()
        .unwrap_or_else(|| panic!("missing draft"));
    assert!(draft.disk_conflict_state.is_some() && draft.draft.word_wrap);
    assert_eq!(
        std::fs::read_to_string(&path).ok().as_deref(),
        Some(external)
    );
    app.dispatch_message(WorkbenchMsg::SettingsH3(action::KEEP_EDITING))
        .unwrap_or_else(|error| panic!("keep: {error}"));
    std::fs::remove_file(&path).unwrap_or_else(|error| panic!("remove: {error}"));
    std::fs::create_dir(&path).unwrap_or_else(|error| panic!("block: {error}"));
    app.dispatch_message(WorkbenchMsg::SettingsH3(action::OK))
        .unwrap_or_else(|error| panic!("ok: {error}"));
    let state = &app
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0;
    assert!(state.shell.settings_open);
    assert!(
        state
            .shell
            .settings
            .draft_session
            .as_ref()
            .is_some_and(|s| s.error.is_some() && s.draft.word_wrap)
    );
    drop(app);
    let _ = std::fs::remove_dir_all(dir);
}
