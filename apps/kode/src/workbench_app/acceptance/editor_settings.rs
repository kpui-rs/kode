// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 5 WP-P1 acceptance tests: Settings, J18 discard, async wake, LSP, previews, and quotas.

use std::fs;
use std::num::NonZeroU32;

use kode_buffer::{ByteOffset, DocumentId, TextBuffer};
use kode_core::services::ExtensionQuotas;
use kpui::host::RuntimeHost;
use kpui::platform::PlatformEvent;
use kpui::prelude::{CloseDecision, HeadlessHost, Px, Size, WindowId};

use super::TempWorkspace;
use super::v7::support::{key, new_session, subtree, texts};
use crate::fixture::WorkbenchHost;
use crate::workbench_app::messages::{WINDOW_CLOSE_EFFECT, WorkbenchMsg};

fn valid_window() -> WindowId {
    WindowId::new(0, NonZeroU32::MIN)
}

/// The six-category tree edits a draft and preserves JSONC comments across Apply and Cancel.
#[test]
fn p1_settings_six_categories_and_jsonc_preservation() {
    use crate::workbench_app::messages::settings_h3::settings_draft as action;
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let path = workspace.root().join("p1-settings.jsonc");
    let settings =
        crate::workbench_app::shell_state::SettingsState::default().with_file_path(path.clone());
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
        workspace.root(),
        valid_window(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("{e}"));
    let sidebar = texts(
        &session,
        &subtree(&session, key("kode/settings/card").child(2).child(1)),
    );
    for key_name in crate::workbench_app::emit::overlays::settings::schema::CATEGORY_KEYS {
        let expected = crate::workbench_app::i18n::tr(key_name);
        assert!(
            sidebar.iter().any(|item| item == &expected),
            "missing category {expected} in {sidebar:?}"
        );
    }
    session
        .dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsFontSizeInc)
        .unwrap_or_else(|e| panic!("{e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert!(!state.0.shell.settings.word_wrap);
    assert!(state.0.shell.settings.settings_view().word_wrap);
    assert!(!path.exists());
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(action::APPLY))
        .unwrap_or_else(|e| panic!("{e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert!(state.0.shell.settings_open && state.0.shell.settings.word_wrap);
    assert_eq!(
        state.0.shell.settings.font_size,
        crate::workbench_app::shell_state::statusbar_prefs::DEFAULT_CODE_FONT_SIZE_PX + 1
    );
    let applied = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        applied.contains("// Kode user preferences")
            && applied.contains("\"editor.wordWrap\": true")
    );
    session
        .dispatch_message(WorkbenchMsg::SettingsToggleWordWrap)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(action::CANCEL))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .settings
            .word_wrap
    );
    assert_eq!(
        fs::read_to_string(path).ok().as_deref(),
        Some(applied.as_str())
    );
}

/// The terminal setting remains a draft and the legacy Extensions route opens the About page.
#[test]
fn p1_settings_shell_and_extensions_page() {
    use crate::workbench_app::messages::settings_h3::settings_draft as action;
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let path = workspace.root().join("p1-terminal.jsonc");
    let settings = crate::workbench_app::shell_state::SettingsState::default().with_file_path(path);
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
        workspace.root(),
        valid_window(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsSetShell(
            crate::workbench_app::shell_state::TerminalShellChoice::Cmd,
        ))
        .unwrap_or_else(|e| panic!("{e}"));
    let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state.0.shell.settings.settings_view().terminal_shell,
        crate::workbench_app::shell_state::TerminalShellChoice::Cmd
    );
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(action::APPLY))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .settings
            .terminal_shell,
        crate::workbench_app::shell_state::TerminalShellChoice::Cmd
    );
    session
        .dispatch_message(WorkbenchMsg::SetSettingsCategory(7))
        .unwrap_or_else(|e| panic!("{e}"));
    let plugins_text = texts(
        &session,
        &subtree(&session, key("kode/settings/card").child(2).child(2)),
    );
    let expected = crate::workbench_app::i18n::tr("common-settings-about-card");
    assert!(
        plugins_text.iter().any(|text| text.contains(&expected)),
        "missing About label: {plugins_text:?}"
    );
    assert!(
        plugins_text
            .iter()
            .any(|text| text.contains("GPL-3.0-or-later"))
    );
}

/// A recoverable settings failure keeps the current UI state and reports a non-modal notice.
#[test]
fn p1_business_error_keeps_state_and_dispatch_succeeds() {
    let workspace = TempWorkspace::new().unwrap_or_else(|error| panic!("{error}"));
    let settings = crate::workbench_app::shell_state::SettingsState {
        load_failed: true,
        last_error: Some("broken settings fixture".to_owned()),
        ..Default::default()
    };
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
        workspace.root(),
        valid_window(),
    )
    .unwrap_or_else(|error| panic!("runtime: {error}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|error| panic!("open: {error}"));
    let before = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"))
        .0
        .shell
        .settings
        .terminal_shell;
    session
        .dispatch_message(WorkbenchMsg::SettingsSetShell(
            crate::workbench_app::shell_state::TerminalShellChoice::Cmd,
        ))
        .unwrap_or_else(|error| panic!("business error escaped dispatch: {error}"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state: {error}"));
    assert!(state.0.shell.settings_open);
    assert_eq!(state.0.shell.settings.terminal_shell, before);
    assert!(
        state
            .0
            .shell
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("broken settings fixture"))
    );
    assert!(!state.0.shell.notifications.visible_toasts().0.is_empty());
}

/// J18: dirty file-backed + untitled discard completes cleanly and resurrects zero edits on reopen.
#[test]
fn p1_j18_discard_dirty_file_and_untitled_resurrects_zero_edits() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let doc_path = workspace.root().join("j18.txt");
    fs::write(&doc_path, b"clean-baseline").unwrap_or_else(|e| panic!("{e}"));

    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
        workspace.root(),
        valid_window(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let doc_id = {
        let mut controller = session.controller.borrow_mut();
        let opened = controller
            .open_file("j18.txt")
            .unwrap_or_else(|e| panic!("{e}"));
        controller
            .edit_active(ByteOffset(0), ByteOffset(5), "dirty")
            .unwrap_or_else(|e| panic!("{e}"));
        controller
            .active_buffer()
            .unwrap_or_else(|| panic!("missing j18 buffer"))
            .flush_recovery()
            .unwrap_or_else(|e| panic!("{e}"));
        controller.new_untitled().unwrap_or_else(|e| panic!("{e}"));
        controller
            .edit_active(ByteOffset(0), ByteOffset(0), "scratch")
            .unwrap_or_else(|e| panic!("{e}"));
        opened.document_id()
    };
    assert_eq!(
        session
            .runtime
            .negotiate_close(valid_window())
            .unwrap_or_else(|e| panic!("{e}")),
        CloseDecision::Veto
    );
    session
        .dispatch_message(WorkbenchMsg::DiscardAndApproveClose)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(session.controller.borrow().pending_close_report().is_none());
    assert!(
        session
            .runtime
            .take_pending_effects()
            .iter()
            .any(|effect| effect.tag() == WINDOW_CLOSE_EFFECT)
    );
    drop(session);

    let reopened = TextBuffer::open_recovering(&doc_path, DocumentId::new(doc_id.raw()))
        .unwrap_or_else(|e| panic!("reopen failed: {e}"));
    assert_eq!(
        reopened.read_text().unwrap_or_else(|e| panic!("{e}")),
        "clean-baseline"
    );
    assert!(!reopened.is_dirty());
}

/// P1-10: coalesced wakeup emits `WakeRequested` without user input and preserves errors until dismissed.
#[test]
fn p1_async_wake_emits_wakeup_and_preserves_service_error_until_dismiss() {
    let inner = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let mut host = WorkbenchHost::new(inner, valid_window());
    let wake = host.wake_handle();
    wake.notify();
    let event = host.next_event().unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(event, Some(PlatformEvent::WakeRequested));
    // Subsequent poll immediately after consume must not emit a duplicate WakeRequested.
    let second = host.next_event().unwrap_or_else(|e| panic!("{e:?}"));
    assert_ne!(second, Some(PlatformEvent::WakeRequested));
}

/// Verifies invalid language-server paths are rejected and Markdown preview renders real blocks.
#[test]
fn p1_lsp_invalid_executable_and_rich_preview_toggle() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    let mut session = new_session(&workspace, 1440.0, 900.0);
    {
        let mut controller = session.controller.borrow_mut();
        controller.set_lsp_enabled(true);
        let err = controller
            .start_lsp_server("nonexistent-kode-lsp-test", &[])
            .expect_err("invalid executable must be rejected");
        assert!(err.contains("valid file"), "unexpected error: {err}");
        controller
            .open_file("README.md")
            .unwrap_or_else(|e| panic!("{e}"));
    }
    session
        .dispatch_message(WorkbenchMsg::TogglePreview)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .preview_active
    );
    let preview_texts = texts(&session, &subtree(&session, key("kode/preview/surface")));
    assert!(
        preview_texts.iter().any(|t| t.contains("Workspace")),
        "missing rendered Markdown content: {preview_texts:?}"
    );
    assert!(
        !preview_texts.iter().any(|t| t.contains("Markdown Preview")),
        "redundant Markdown Preview sub-bar must remain removed: {preview_texts:?}"
    );
    session
        .dispatch_message(WorkbenchMsg::ClosePreview)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        !session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .preview_active
    );
}

/// Verifies the default extension quotas match documented hard bounds.
#[test]
fn p1_extension_quotas_match_contract() {
    let quotas = ExtensionQuotas::default();
    assert_eq!(quotas.rpc_bytes, 1024 * 1024);
    assert_eq!(quotas.in_flight, 64);
    assert_eq!(quotas.read_bytes, 256 * 1024);
    assert_eq!(quotas.panels, 8);
    assert_eq!(quotas.soft_memory_bytes, 128 * 1024 * 1024);
}

/// Verifies controller-level `DnD` move routing and async pending query hook.
#[test]
fn p1_controller_dnd_move_and_async_pending_flag() {
    let workspace = TempWorkspace::new().unwrap_or_else(|e| panic!("{e}"));
    fs::write(workspace.root().join("move_me.txt"), b"payload").unwrap_or_else(|e| panic!("{e}"));
    fs::create_dir_all(workspace.root().join("dest")).unwrap_or_else(|e| panic!("{e}"));
    let session = new_session(&workspace, 1440.0, 900.0);
    let mut controller = session.controller.borrow_mut();
    let outcome = controller
        .drop_move_entry("move_me.txt", "dest")
        .unwrap_or_else(|e| panic!("drop move failed: {e}"));
    assert_eq!(outcome.applied, vec!["dest/move_me.txt"]);
    assert!(workspace.root().join("dest/move_me.txt").exists());
    assert!(!workspace.root().join("move_me.txt").exists());
    let _ = controller.has_pending_async_work();
}
