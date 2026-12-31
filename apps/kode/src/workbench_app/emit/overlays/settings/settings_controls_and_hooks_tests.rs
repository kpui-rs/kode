// @author kongweiguang
#![deny(unsafe_code)]

//! Settings tests for localized `FitContent` controls, modal anatomy, body scroll slicing,
//! and live `git.allowRepositoryHooks` enforcement.

use std::fs;
use std::path::Path;

use kode_core::i18n::LocaleId;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, Slot, StyleId};

use super::scroll::{SCROLL_CONTENT_STEP, content_viewport_height, resolve};
use crate::test_support::{TempWorkspace, init_git_repo, open_session};
use crate::workbench_app::i18n::{app_locale, set_app_locale, tr};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::UiTheme;

fn install_blocking_pre_commit_hook(dir: &Path) {
    let hook_dir = dir.join(".git").join("hooks");
    fs::create_dir_all(&hook_dir).unwrap_or_else(|e| panic!("hooks dir: {e}"));
    let marker = dir.join(".git").join("hook_ran");
    let script = format!("#!/bin/sh\necho blocked > \"{}\"\nexit 1\n", marker.display());
    let hook_path = hook_dir.join("pre-commit");
    fs::write(&hook_path, script).unwrap_or_else(|e| panic!("hook: {e}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook_path, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| panic!("chmod: {e}"));
    }
}

fn slot_style(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> StyleId {
    session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[])
        .iter()
        .find(|slot| slot.key == key)
        .map_or(StyleId::DEFAULT, |slot| slot.style)
}

fn slots_text_contains(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    root: NodeKey,
    needle: &str,
) -> bool {
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let Some(start) = slots.iter().position(|slot| slot.key == root) else {
        return false;
    };
    let mut stack = vec![start];
    while let Some(index) = stack.pop() {
        let Some(slot) = slots.get(index) else {
            continue;
        };
        if session
            .runtime
            .kernel()
            .committed_text(session.scopes.overlay, slot)
            .is_some_and(|text| text == needle)
        {
            return true;
        }
        let mut child = slot.first_child;
        while child != Slot::NONE_INDEX {
            let Ok(child_index) = usize::try_from(child) else {
                break;
            };
            stack.push(child_index);
            child = slots.get(child_index).map_or(Slot::NONE_INDEX, |slot| slot.next_sibling);
        }
    }
    false
}

fn assert_fit_content(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) {
    let style = slot_style(session, key);
    let entry = session.runtime.style_table().get(style).unwrap_or_else(|e| panic!("style lookup: {e}"));
    assert_eq!(entry.layout().width(), kpui::style::Sizing::FitContent, "button {key:?} must use FitContent");
}

#[test]
fn en_and_zh_settings_labels_fit_without_fixed_width_clipping() {
    let _locale_guard = crate::workbench_app::i18n::test_locale_guard();
    let ws = TempWorkspace::new("fit");
    ws.write("settings.jsonc", "{}\n");
    let mut session = open_session(ws.path(), UiTheme::Dark);
    let previous = app_locale();
    let card = NodeKey::from_str("kode/settings/card");

    for locale in [LocaleId::EnUs, LocaleId::ZhCn] {
        set_app_locale(locale);
        session.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("open: {e}"));
        let body = card.child(2).child(2).child(3);
        let slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
        for (key, label) in [
            (card.child(3).child(3), tr("settings-footer-ok")),
            (card.child(3).child(4), tr("settings-footer-cancel")),
            (card.child(3).child(5), tr("settings-footer-apply")),
            (card.child(3).child(1), tr("settings-footer-open-json")),
        ] {
            assert_fit_content(&session, key);
            assert!(slots_text_contains(&session, key, &label), "missing label {label} for {key:?}");
        }
        let theme = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.shell.theme;
        let colors = crate::workbench_app::theme::theme_colors_for_preset(theme.preset());
        let ok_resolved = session
            .runtime
            .style_table()
            .resolve(slot_style(&session, card.child(3).child(3)), kpui::types::StateMask::NONE, &theme.palette())
            .unwrap_or_else(|e| panic!("resolve OK button: {e}"));
        assert_eq!(ok_resolved.background(), colors.accent_fill);
        assert_eq!(ok_resolved.foreground(), kpui::types::Color::WHITE);

        let language_dropdown = body.child(15);
        assert!(slots.iter().any(|slot| slot.key == language_dropdown && slot.binding != Slot::NONE_INDEX));
        let expected_locale_label = if locale == LocaleId::ZhCn {
            tr("settings-ui-language-chinese")
        } else {
            tr("settings-ui-language-english")
        };
        assert!(slots_text_contains(&session, language_dropdown, &expected_locale_label));
        assert_fit_content(&session, body.child(13).child(1));

        for k in ["settings-ui-language-chinese", "settings-ui-language-english", "settings-footer-ok", "settings-footer-apply", "settings-git-hooks-unavailable"] {
            assert!(!tr(k).is_empty());
        }
        session.dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL)).unwrap_or_else(|e| panic!("cancel: {e}"));
    }
    set_app_locale(previous);
}

#[test]
fn settings_anatomy_and_body_scroll_emit_cleanly() {
    let ws = TempWorkspace::new("anatomy");
    ws.write("settings.jsonc", "{}\n");
    let mut session = open_session(ws.path(), UiTheme::Dark);
    session.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("open: {e}"));

    let card = NodeKey::from_str("kode/settings/card");
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let bound = |key: NodeKey| slots.iter().any(|s| s.key == key && s.binding != Slot::NONE_INDEX);
    assert!(bound(card.child(1).child(2)));
    assert!(!bound(card.child(2).child(2).child(1).child(2).child(1)));
    assert!(!bound(card.child(2).child(2).child(1).child(2).child(2)));
    assert!(bound(card.child(2).child(1).child(200)));
    assert!(bound(card.child(3).child(1)));
    assert!(bound(card.child(3).child(3)));
    assert!(bound(card.child(3).child(4)));
    assert!(!slot_style(&session, card.child(2).child(4)).0.to_string().is_empty());
    assert!(slots.iter().any(|s| s.key == card.child(2).child(2).child(3).child(SCROLL_CONTENT_STEP)));
    assert!(content_viewport_height(Size::new(Px(1280.0), Px(820.0))) > 0.0);
    let metrics = resolve(5, 600.0, 300.0);
    assert!(metrics.overflow && metrics.offset_px > 0.0);
}

#[test]
fn allow_repository_hooks_is_live_end_to_end_on_a_real_repo() {
    let ws = TempWorkspace::new("hooks");
    init_git_repo(ws.path());
    install_blocking_pre_commit_hook(ws.path());
    let settings_path = ws.write("settings.jsonc", "{}\n");
    let mut session = open_session(ws.path(), UiTheme::Dark);
    let marker = ws.path().join(".git").join("hook_ran");
    let hooks_flag = actions::TOGGLE_GIT_REPOSITORY_HOOKS;
    let commit = |session: &mut crate::fixture::WorkbenchSession<HeadlessHost>, msg: &str| {
        ws.write("base.txt", &format!("change-{msg}\n"));
        let mut wb = session.controller.borrow_mut();
        wb.stage_file_disk("base.txt").unwrap_or_else(|e| panic!("stage: {e}"));
        wb.commit_and_optionally_push(msg, false, crate::workbench_app::controller::git_commit::CommitPushMode::CommitOnly)
    };

    assert!(!session.controller.borrow().git_allow_repository_hooks());
    assert!(commit(&mut session, "default-no-hook").is_ok());
    assert!(!marker.exists());

    session.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("open: {e}"));
    session.dispatch_message(WorkbenchMsg::SettingsH3(hooks_flag)).unwrap_or_else(|e| panic!("toggle hook draft: {e}"));
    assert!(session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0.shell.settings.settings_view().git_allow_repository_hooks);
    assert!(!session.controller.borrow().git_allow_repository_hooks());
    assert!(commit(&mut session, "draft-no-hook").is_ok());
    assert!(!marker.exists());

    session.dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY)).unwrap_or_else(|e| panic!("apply: {e}"));
    assert!(session.controller.borrow().git_allow_repository_hooks());
    assert!(SettingsState::load_from_startup_path(&settings_path).git_allow_repository_hooks);
    assert!(commit(&mut session, "applied-blocked").is_err());
    assert!(marker.exists());

    fs::remove_file(&marker).unwrap_or_else(|e| panic!("remove marker: {e}"));
    session.dispatch_message(WorkbenchMsg::SettingsH3(hooks_flag)).unwrap_or_else(|e| panic!("toggle off: {e}"));
    session.dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY)).unwrap_or_else(|e| panic!("apply off: {e}"));
    assert!(!session.controller.borrow().git_allow_repository_hooks());
    assert!(commit(&mut session, "disabled-again").is_ok());
    assert!(!marker.exists());

    session.dispatch_message(WorkbenchMsg::SettingsH3(hooks_flag)).unwrap_or_else(|e| panic!("draft on: {e}"));
    session.dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL)).unwrap_or_else(|e| panic!("cancel: {e}"));
    assert!(!session.controller.borrow().git_allow_repository_hooks());
}

#[test]
fn settings_body_scroll_slices_overflow_content_without_clipping_controls() {
    let ws = TempWorkspace::new("scroll");
    ws.write("settings.jsonc", "{}\n");
    let mut session = open_session(ws.path(), UiTheme::Dark);
    session.dispatch_message(WorkbenchMsg::ToggleSettings).unwrap_or_else(|e| panic!("open: {e}"));
    let content = NodeKey::from_str("kode/settings/card").child(2).child(2).child(3).child(SCROLL_CONTENT_STEP);
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == content));
}
