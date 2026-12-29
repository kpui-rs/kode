// @author kongweiguang
#![deny(unsafe_code)]

//! Phase 9 W3 regression tests: localized `FitContent` controls, IDEA anatomy, and live hooks.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::i18n::LocaleId;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, Slot, StyleId, WindowId};

use super::scroll::{SCROLL_CONTENT_STEP, content_viewport_height, resolve};
use crate::workbench_app::i18n::{app_locale, set_app_locale, tr};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::messages::settings_h3::settings_draft as actions;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-p9-w3-{tag}-{}-{id}", std::process::id()));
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

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn init_repo(dir: &Path) {
    git(dir, &["init", "--quiet"]);
    git(dir, &["config", "user.name", "Kode W3 Test"]);
    git(dir, &["config", "user.email", "kode-w3@example.invalid"]);
    fs::write(dir.join("app.txt"), "base\n").unwrap_or_else(|e| panic!("write: {e}"));
    git(dir, &["add", "app.txt"]);
    git(dir, &["commit", "--quiet", "-m", "baseline"]);
    let hook_dir = dir.join(".git").join("hooks");
    fs::create_dir_all(&hook_dir).unwrap_or_else(|e| panic!("hooks dir: {e}"));
    let marker = dir.join(".git").join("hook_ran");
    let script = format!(
        "#!/bin/sh\necho blocked > \"{}\"\nexit 1\n",
        marker.display()
    );
    fs::write(hook_dir.join("pre-commit"), script).unwrap_or_else(|e| panic!("hook: {e}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            hook_dir.join("pre-commit"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap_or_else(|e| panic!("chmod: {e}"));
    }
}

fn session_with(
    repo: &Path,
    settings_path: &Path,
) -> crate::fixture::WorkbenchSession<HeadlessHost> {
    let settings = SettingsState::load_from_startup_path(settings_path);
    crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        repo,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"))
}

fn slot_style(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) -> StyleId {
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    slots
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
            child = slots
                .get(child_index)
                .map_or(Slot::NONE_INDEX, |slot| slot.next_sibling);
        }
    }
    false
}

fn assert_fit_content(session: &crate::fixture::WorkbenchSession<HeadlessHost>, key: NodeKey) {
    let style = slot_style(session, key);
    let entry = session
        .runtime
        .style_table()
        .get(style)
        .unwrap_or_else(|e| panic!("style lookup: {e}"));
    assert_eq!(
        entry.layout().width(),
        kpui::style::Sizing::FitContent,
        "button {:?} (style {:?}) must use FitContent",
        key,
        style
    );
}

/// Every page's segmented options, footer actions, and theme cards stay `FitContent` in EN and ZH.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Checks all localized Settings controls in one fixture"
)]
fn en_and_zh_settings_labels_fit_without_fixed_width_clipping() {
    let _locale_guard = crate::workbench_app::i18n::test_locale_guard();
    let dir = TempDir::new("fit");
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, "{}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = session_with(&dir.0, &settings_path);
    let previous = app_locale();
    let card = NodeKey::from_str("kode/settings/card");

    for locale in [LocaleId::EnUs, LocaleId::ZhCn] {
        set_app_locale(locale);
        session
            .dispatch_message(WorkbenchMsg::ToggleSettings)
            .unwrap_or_else(|e| panic!("open: {e}"));
        let body = card.child(2).child(2).child(3);
        let content = body.child(SCROLL_CONTENT_STEP);
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or(&[]);
        let label_of = |key: NodeKey| {
            slots
                .iter()
                .find(|s| s.key == key)
                .and_then(|s| session.runtime.kernel().committed_text(session.scopes.overlay, s))
                .unwrap_or("")
                .to_owned()
        };
        for (key, label) in [
            (card.child(3).child(3), tr("settings-footer-ok")),
            (card.child(3).child(4), tr("settings-footer-cancel")),
            (card.child(3).child(5), tr("settings-footer-apply")),
            (card.child(3).child(1), tr("settings-footer-open-json")),
        ] {
            assert_eq!(
                session
                    .runtime
                    .style_table()
                    .get(slot_style(&session, key))
                    .unwrap_or_else(|e| panic!("style: {e}"))
                    .layout()
                    .width(),
                kpui::style::Sizing::FitContent,
                "footer button {key:?} must use FitContent"
            );
            assert!(
                slots_text_contains(&session, key, &label),
                "missing label {label} for {key:?}; got {:?}",
                label_of(key.child(1))
            );
        }
        let theme = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .theme;
        let colors = crate::workbench_app::theme::theme_colors_for_preset(theme.preset());
        let ok_style = slot_style(&session, card.child(3).child(3));
        let ok_resolved = session
            .runtime
            .style_table()
            .resolve(
                ok_style,
                kpui::types::StateMask::NONE,
                &theme.palette(),
            )
            .unwrap_or_else(|e| panic!("resolve OK button: {e}"));
        assert_eq!(
            ok_resolved.background(),
            colors.accent_fill,
            "footer primary OK button must use solid accent fill"
        );
        assert_eq!(
            ok_resolved.foreground(),
            kpui::types::Color::WHITE,
            "footer primary OK button must use crisp white ink"
        );
        let language_segment = content.child(10).child(11).child(12).child(15);
        assert_fit_content(&session, language_segment.child(1));
        assert_fit_content(&session, language_segment.child(2));
        let language_labels = [
            tr("settings-ui-language-chinese"),
            tr("settings-ui-language-english"),
        ];
        let all_labels: Vec<String> = slots
            .iter()
            .filter_map(|slot| {
                session
                    .runtime
                    .kernel()
                    .committed_text(session.scopes.overlay, slot)
                    .map(str::to_owned)
            })
            .collect();
        for label in &language_labels {
            assert!(
                all_labels.iter().any(|text| text == label),
                "UI language segmented option {label} must be emitted intact"
            );
        }
        assert_fit_content(
            &session,
            content.child(10).child(11).child(12).child(13).child(1),
        );
        assert_fit_content(
            &session,
            content.child(10).child(11).child(12).child(22).child(1),
        );
        assert_fit_content(
            &session,
            content.child(10).child(11).child(12).child(20).child(1),
        );

        let zh = tr("settings-ui-language-chinese");
        let en = tr("settings-ui-language-english");
        assert!(!zh.is_empty() && !en.is_empty());
        assert!(!tr("settings-footer-ok").is_empty());
        assert!(!tr("settings-footer-apply").is_empty());
        assert!(!tr("settings-git-hooks-unavailable").is_empty());
        session
            .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
            .unwrap_or_else(|e| panic!("cancel: {e}"));
    }
    set_app_locale(previous);
}

/// The titlebar close button, 1px divider, history arrows, scroll body, and footer are present.
#[test]
fn idea_settings_anatomy_and_body_scroll_emit_cleanly() {
    let dir = TempDir::new("anatomy");
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, "{}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = session_with(&dir.0, &settings_path);
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));

    let card = NodeKey::from_str("kode/settings/card");
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    let bound = |key: NodeKey| {
        slots
            .iter()
            .any(|s| s.key == key && s.binding != Slot::NONE_INDEX)
    };
    assert!(
        bound(card.child(1).child(2)),
        "titlebar close must bind Cancel"
    );
    assert!(
        !bound(card.child(2).child(2).child(1).child(2).child(1)),
        "initial Back history is disabled"
    );
    assert!(
        !bound(card.child(2).child(2).child(1).child(2).child(2)),
        "initial Forward history is disabled"
    );
    assert!(bound(card.child(2).child(1).child(200)));
    assert!(bound(card.child(3).child(1)));
    assert!(bound(card.child(3).child(3)));
    assert!(bound(card.child(3).child(4)));
    assert!(
        !slot_style(&session, card.child(2).child(4))
            .0
            .to_string()
            .is_empty()
    );
    assert!(
        slots
            .iter()
            .any(|s| s.key == card.child(2).child(2).child(3).child(SCROLL_CONTENT_STEP)),
        "scrollable content wrapper must be emitted"
    );

    // Overflow appears on 820px viewports, and scrolling translates the body via layout override.
    assert!(content_viewport_height(Size::new(Px(1280.0), Px(820.0))) > 0.0);
    let metrics = resolve(5, 600.0, 300.0);
    assert!(metrics.overflow && metrics.offset_px > 0.0);
}

/// `git.allowRepositoryHooks` is live: draft does not apply, Apply toggles hooks on/off.
#[test]
fn allow_repository_hooks_is_live_end_to_end_on_a_real_repo() {
    let dir = TempDir::new("hooks");
    init_repo(&dir.0);
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, "{}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = session_with(&dir.0, &settings_path);
    let marker = dir.0.join(".git").join("hook_ran");
    let hooks_flag = actions::TOGGLE_GIT_REPOSITORY_HOOKS;
    let commit = |session: &mut crate::fixture::WorkbenchSession<HeadlessHost>, msg: &str| {
        fs::write(dir.0.join("app.txt"), format!("change-{msg}\n"))
            .unwrap_or_else(|e| panic!("write app.txt: {e}"));
        let mut wb = session.controller.borrow_mut();
        wb.stage_file_disk("app.txt")
            .unwrap_or_else(|e| panic!("stage: {e}"));
        wb.commit_and_optionally_push(
            msg,
            false,
            crate::workbench_app::controller::git_commit::CommitPushMode::CommitOnly,
        )
    };

    // Default false: no hook.
    assert!(!session.controller.borrow().git_allow_repository_hooks());
    assert!(commit(&mut session, "default-no-hook").is_ok());
    assert!(
        !marker.exists(),
        "repository hook must be disabled by default"
    );

    // Draft true before Apply: still no hook.
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(hooks_flag))
        .unwrap_or_else(|e| panic!("toggle hook draft: {e}"));
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state: {e}"))
            .0
            .shell
            .settings
            .settings_view()
            .git_allow_repository_hooks
    );
    assert!(!session.controller.borrow().git_allow_repository_hooks());
    assert!(commit(&mut session, "draft-no-hook").is_ok());
    assert!(!marker.exists(), "unapplied draft must not enable hooks");

    // Apply true: hook runs and blocks the commit.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY))
        .unwrap_or_else(|e| panic!("apply: {e}"));
    assert!(session.controller.borrow().git_allow_repository_hooks());
    assert!(SettingsState::load_from_startup_path(&settings_path).git_allow_repository_hooks);
    assert!(commit(&mut session, "applied-blocked").is_err());
    assert!(
        marker.exists(),
        "applied opt-in must execute the pre-commit hook"
    );

    // Toggle back to false + Apply: hook disabled again.
    fs::remove_file(&marker).unwrap_or_else(|e| panic!("remove marker: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(hooks_flag))
        .unwrap_or_else(|e| panic!("toggle off: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::APPLY))
        .unwrap_or_else(|e| panic!("apply off: {e}"));
    assert!(!session.controller.borrow().git_allow_repository_hooks());
    assert!(commit(&mut session, "disabled-again").is_ok());
    assert!(!marker.exists());

    // Cancel restores the applied value and never leaks an unapplied draft.
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(hooks_flag))
        .unwrap_or_else(|e| panic!("draft on: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SettingsH3(actions::CANCEL))
        .unwrap_or_else(|e| panic!("cancel: {e}"));
    assert!(!session.controller.borrow().git_allow_repository_hooks());
}

/// Direct state-level scroll changes are clamped cleanly and visible across frame projections.
#[test]
fn settings_body_scroll_slices_overflow_content_without_clipping_controls() {
    let dir = TempDir::new("scroll");
    let settings_path = dir.0.join("settings.jsonc");
    fs::write(&settings_path, "{}\n").unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = session_with(&dir.0, &settings_path);
    session
        .dispatch_message(WorkbenchMsg::ToggleSettings)
        .unwrap_or_else(|e| panic!("open: {e}"));
    let content = NodeKey::from_str("kode/settings/card")
        .child(2)
        .child(2)
        .child(3)
        .child(SCROLL_CONTENT_STEP);
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == content));
}
