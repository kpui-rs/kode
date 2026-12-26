// @author kongweiguang
#![deny(unsafe_code)]

//! Bridges `ops_recovery::LogRingBuffer` into live `OutputHub::System` and `NotificationStore`.

use super::notifications::{NotificationRequest, ToastSeverity};
use super::output::{OutputChannel, OutputLevel};
use crate::ops_recovery::{LogLevel, take_logs};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::shell_state::ShellState;

/// Drains buffered startup/runtime `LogRingBuffer` records into `OutputHub::System` and raises
/// user-facing Toasts for `--safe-mode` and `.corrupt.bak` config recovery.
pub(crate) fn flush_ops_logs(shell: &mut ShellState, now_ms: u64) {
    for entry in take_logs() {
        let level = match entry.level {
            LogLevel::Trace | LogLevel::Debug => OutputLevel::Trace,
            LogLevel::Info => OutputLevel::Info,
            LogLevel::Warn => OutputLevel::Warn,
            LogLevel::Error => OutputLevel::Error,
        };
        let line = format!("[{}] {}", entry.subsystem, entry.message);
        let _ = shell.output_hub.push(OutputChannel::System, level, now_ms, &line);
        if entry.subsystem == "safe-mode" {
            let _ = shell.notifications.push(
                NotificationRequest {
                    progress_key: Some("ops-safe-mode".to_owned()),
                    severity: ToastSeverity::Info,
                    title: tr("ops-safe-mode-title"),
                    body: tr("ops-safe-mode-body"),
                    progress: None,
                    actions: Vec::new(),
                    source: "ops",
                },
                now_ms,
            );
        } else if entry.subsystem == "settings-recovery" {
            let bak_path = entry.message.split(" (").next().unwrap_or(&entry.message);
            let _ = shell.notifications.push(
                NotificationRequest {
                    progress_key: Some("ops-corrupt-bak".to_owned()),
                    severity: ToastSeverity::Warning,
                    title: tr("ops-corrupt-backup-title"),
                    body: tr_args(
                        "ops-corrupt-backup-body",
                        &[("path", kode_core::i18n::ArgValue::Str(bak_path))],
                    ),
                    progress: None,
                    actions: Vec::new(),
                    source: "settings",
                },
                now_ms,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::ops_recovery::{LogLevel, record_log, set_safe_mode};
    use crate::theme::ThemeCatalogSnapshot;
    use crate::workbench_app::shell_state::SettingsState;

    #[test]
    fn corrupt_settings_recovery_and_safe_mode_flow_to_output_and_toasts() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-p7-4-ops-{nanos}"));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        let cfg = dir.join("settings.jsonc");
        fs::write(&cfg, "{ broken jsonc").unwrap_or_else(|e| panic!("write cfg: {e}"));
        fs::write(
            dir.join("user-theme.jsonc"),
            r##"{ "name": "User Custom", "base": "kode-dark", "colors": { "card": "#112233" } }"##,
        )
        .unwrap_or_else(|e| panic!("write theme: {e}"));

        set_safe_mode(true);
        record_log(LogLevel::Info, "safe-mode", "safe mode test");
        let loaded = SettingsState::load_from_startup_path(&cfg);
        assert!(loaded.load_failed, "corrupt settings stay write-locked to preserve original bytes");
        assert!(!loaded.plugins_auto_activate, "safe mode disables plugin auto-activate");
        assert!(dir.join("settings.jsonc.corrupt.bak").is_file());

        let snap = ThemeCatalogSnapshot::load_with_assets_and_safe_mode(None, Some(&dir), true);
        assert!(!snap.entries.contains_key("user-theme"), "safe mode must skip user themes");
        let normal_snap = ThemeCatalogSnapshot::load_with_assets_and_safe_mode(None, Some(&dir), false);
        assert!(normal_snap.entries.contains_key("user-theme"), "normal mode loads user themes");
        set_safe_mode(false);

        let mut shell = ShellState::default();
        flush_ops_logs(&mut shell, 1_000);
        let lines = shell.output_hub.filtered_lines(OutputChannel::System, &[]);
        assert!(lines.iter().any(|l| l.message.contains("safe-mode")));
        assert!(lines.iter().any(|l| l.message.contains("settings-recovery")));
        assert!(shell.notifications.filtered_history().len() >= 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
