// @author kongweiguang
#![deny(unsafe_code)]

//! WP-G3 headless acceptance tests for the 16-category Settings Center, 8 pure Kode themes,
//! and real `git.autoRefresh` watcher gating.

use std::fs;
use std::process::Command as ProcessCommand;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_core::workbench::{BUILTIN_KODE_THEMES, SettingsCategory16};

use super::{
    SETTINGS_HEADER_HEIGHT_PX, SETTINGS_HEIGHT_PX, SETTINGS_NAV_WIDTH_PX, SETTINGS_RADIUS_CARD_PX,
    SETTINGS_ROW_DESC_HEIGHT_PX, SETTINGS_ROW_HEIGHT_PX, SETTINGS_SWITCH_H_PX,
    SETTINGS_SWITCH_W_PX, SETTINGS_WIDTH_PX, category16_matches_query,
};
use crate::theme::KodeThemeId;
use crate::workbench_app::KodeWorkbench;

#[test]
fn settings_card_constants_and_16_categories_match_kode_v5() {
    assert!((SETTINGS_WIDTH_PX - 800.0).abs() < f32::EPSILON);
    assert!((SETTINGS_HEIGHT_PX - 560.0).abs() < f32::EPSILON);
    assert!((SETTINGS_NAV_WIDTH_PX - 200.0).abs() < f32::EPSILON);
    assert!((SETTINGS_HEADER_HEIGHT_PX - 52.0).abs() < f32::EPSILON);
    assert!((SETTINGS_RADIUS_CARD_PX - 12.0).abs() < f32::EPSILON);
    assert!((SETTINGS_ROW_HEIGHT_PX - 40.0).abs() < f32::EPSILON);
    assert!((SETTINGS_ROW_DESC_HEIGHT_PX - 54.0).abs() < f32::EPSILON);
    assert!((SETTINGS_SWITCH_W_PX - 32.0).abs() < f32::EPSILON);
    assert!((SETTINGS_SWITCH_H_PX - 18.0).abs() < f32::EPSILON);
    assert_eq!(SettingsCategory16::ALL.len(), 16);
    assert!(category16_matches_query(SettingsCategory16::Modules, "threads"));
    assert!(category16_matches_query(SettingsCategory16::Appearance, "kode-dark"));
    assert!(!category16_matches_query(SettingsCategory16::About, "terminal"));
}

#[test]
fn settings_builtin_theme_ids_match_kode_theme_catalog() {
    assert_eq!(KodeThemeId::ALL.len(), 8);
    let ids: Vec<&str> = KodeThemeId::ALL.into_iter().map(KodeThemeId::id).collect();
    assert_eq!(ids.as_slice(), &BUILTIN_KODE_THEMES);
}

#[test]
fn settings_git_auto_refresh_stops_background_poll() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kode-wp-g3-git-autorefresh-{}-{nonce}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let init = ProcessCommand::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["init", "-b", "main"])
        .output()
        .unwrap_or_else(|e| panic!("git init failed: {e}"));
    assert!(init.status.success(), "git init returned non-zero status");

    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("workbench init failed: {e}"));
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

    let _ = fs::remove_dir_all(&dir);
}
