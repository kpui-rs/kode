// @author kongweiguang
#![deny(unsafe_code)]

//! Bridges `ops_recovery::LogRingBuffer` into live `OutputHub::System` and `NotificationStore`.

use super::notifications::{NotificationRequest, ToastSeverity};
use super::output::{OutputChannel, OutputLevel};
use crate::ops_recovery::{LogEntry, LogLevel, take_logs};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::shell_state::ShellState;

/// Drains buffered startup/runtime `LogRingBuffer` records into `OutputHub::System` and raises
/// user-facing Toasts for `--safe-mode` and `.corrupt.bak` config recovery.
pub(crate) fn flush_ops_logs(shell: &mut ShellState, now_ms: u64) {
    flush_ops_logs_from(shell, now_ms, take_logs());
}

/// Bridges an explicit slice of structured log entries into `OutputHub::System` and Toasts.
///
/// Separating ingestion from global ring draining lets unit tests exercise the exact production
/// mapping without racing parallel tests that also flush the process-wide `STARTUP_LOG`.
pub(crate) fn flush_ops_logs_from(shell: &mut ShellState, now_ms: u64, entries: Vec<LogEntry>) {
    for entry in entries {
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
            let bak_raw = entry.message.split(" (").next().unwrap_or(&entry.message);
            let bak_short = format_toast_backup_path(bak_raw);
            let _ = shell.notifications.push(
                NotificationRequest {
                    progress_key: Some("ops-corrupt-bak".to_owned()),
                    severity: ToastSeverity::Warning,
                    title: tr("ops-corrupt-backup-title"),
                    body: tr_args(
                        "ops-corrupt-backup-body",
                        &[("path", kode_core::i18n::ArgValue::Str(&bak_short))],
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

/// Elides long backup paths down to a concise basename or `<= 36`-char tail so toasts never clip.
#[must_use]
pub(crate) fn format_toast_backup_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= 36 {
        return trimmed.to_owned();
    }
    if let Some(name) = std::path::Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        && !name.is_empty()
    {
        return name.to_owned();
    }
    let tail: String = trimmed
        .chars()
        .rev()
        .take(35)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("…{tail}")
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
        let _guard = crate::ops_recovery::test_global_ops_guard();
        let _ = take_logs();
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
        // Feed the exact recovered/safe-mode entries directly into the production mapper so
        // concurrent tests calling `messages.rs`'s `flush_ops_logs` cannot drain them mid-test.
        let synthetic_entries = vec![
            LogEntry {
                level: LogLevel::Info,
                subsystem: "safe-mode".to_owned(),
                message: "safe mode test".to_owned(),
            },
            LogEntry {
                level: LogLevel::Warn,
                subsystem: "settings-recovery".to_owned(),
                message: format!(
                    "{} (corrupt jsonc)",
                    dir.join("settings.jsonc.corrupt.bak").display()
                ),
            },
        ];
        flush_ops_logs_from(&mut shell, 1_000, synthetic_entries);
        let _ = take_logs();
        let lines = shell.output_hub.filtered_lines(OutputChannel::System, &[]);
        assert!(lines.iter().any(|l| l.message.contains("safe-mode")));
        assert!(lines.iter().any(|l| l.message.contains("settings-recovery")));
        assert!(shell.notifications.filtered_history().len() >= 2);
        let bak_short = format_toast_backup_path(
            r"C:\Users\24052\.gemini\antigravity\brain\long-dir\settings.jsonc.corrupt.bak",
        );
        assert_eq!(bak_short, "settings.jsonc.corrupt.bak");
        assert!(bak_short.chars().count() <= 36);
        let _ = fs::remove_dir_all(&dir);
    }
}
