// @author kongweiguang
#![deny(unsafe_code)]

//! Headless acceptance tests for the seven Settings categories and Git watcher gating.

use std::time::{Duration, Instant};

use kode_core::workbench::BUILTIN_KODE_THEMES;

use super::super::test_kit::{TempWorkspace, run_git};
use super::schema::{CATEGORY_KEYS, SettingsPageId};
use crate::theme::KodeThemeId;

#[test]
fn settings_tree_has_seven_real_categories_and_searches_both_languages() {
    assert_eq!(CATEGORY_KEYS.len(), 8);
    assert_eq!(SettingsPageId::ALL.len(), 10);
    assert!(SettingsPageId::AppearanceGeneral.matches("主题"));
    assert!(SettingsPageId::EditorFontTabs.matches("indentation"));
    assert!(SettingsPageId::EditorFormatting.matches("formatter"));
    assert!(SettingsPageId::Plugins.matches("plugins"));
    assert!(!SettingsPageId::ToolsPluginsAbout.matches("terminal"));
}

#[test]
fn settings_builtin_theme_ids_match_kode_theme_catalog() {
    assert_eq!(KodeThemeId::ALL.len(), 12);
    let ids: Vec<&str> = KodeThemeId::ALL.into_iter().map(KodeThemeId::id).collect();
    assert_eq!(ids.as_slice(), &BUILTIN_KODE_THEMES);
}

#[test]
fn settings_git_auto_refresh_stops_background_poll() {
    let ws = TempWorkspace::new("settings-git-autorefresh");
    run_git(ws.path(), &["init", "-b", "main"]);

    let mut wb = ws.open_workbench();
    let svc = wb
        .git_service_for_test()
        .unwrap_or_else(|| panic!("expected shared git service"));

    wb.set_git_auto_refresh(false);
    assert!(!wb.git_auto_refresh());
    assert!(!svc.is_auto_refresh_enabled());

    let now = Instant::now();
    svc.notify_fs_change(now, true);
    let actions = svc.poll_watcher(now + Duration::from_secs(5));
    assert!(
        !actions.refresh_status,
        "git.autoRefresh=false must stop watcher-triggered status refreshes"
    );
}
