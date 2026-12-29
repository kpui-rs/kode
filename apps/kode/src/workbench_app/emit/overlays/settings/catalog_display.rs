// @author kongweiguang
#![deny(unsafe_code)]

//! Shared display-path normalization, live LSP master status derivation, and aligned column
//! metrics for Settings -> Language Servers and Editor -> Formatting.

use kode_lsp::LspInstallState;
use kpui::kit::{StatusBadge, StatusBadgeTone};
use kpui::prelude::{NodeKey, SlotWriter, StyleId};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{tr, tr_count};
use crate::workbench_app::services::lsp_manager::LspManagerSnapshot;

/// Fixed column width accommodating status pills (`Installed`, `Not Installed`, `Installing...`).
pub(crate) const STATUS_COL_WIDTH_PX: f32 = 104.0;
/// Fixed column width matching the per-row language server toggle switch track.
pub(crate) const SWITCH_COL_WIDTH_PX: f32 = 36.0;
/// Fixed column width accommodating action buttons (`Install`, `Restart`, `Cancel`, `Bundled`).
pub(crate) const ACTION_COL_WIDTH_PX: f32 = 96.0;

pub(crate) use kode_core::format_display_path;

/// Computes the live master LSP status label from toggle state and current catalog probe states.
///
/// Prevents the master summary line from showing a stale `"Disabled"` string immediately after
/// toggling LSP ON while background probes are in flight or after servers have resolved.
#[must_use]
pub(crate) fn derive_lsp_master_status(
    master_enabled: bool,
    fallback_label: &str,
    snapshot: &LspManagerSnapshot,
) -> String {
    derive_lsp_master_status_with(master_enabled, fallback_label, snapshot, tr, tr_count)
}

fn derive_lsp_master_status_with(
    master_enabled: bool,
    fallback_label: &str,
    snapshot: &LspManagerSnapshot,
    lookup: impl Fn(&str) -> String,
    lookup_count: impl Fn(&str, i64) -> String,
) -> String {
    let disabled_mgr = lookup("lsp-mgr-status-disabled");
    if !master_enabled {
        return disabled_mgr;
    }
    let running_count = snapshot
        .entries
        .iter()
        .filter(|entry| matches!(entry.state, LspInstallState::Running(_)))
        .count();
    if running_count > 0 {
        return lookup_count("lsp-mgr-master-running", running_count as i64);
    }
    let checking_count = snapshot
        .entries
        .iter()
        .filter(|entry| matches!(entry.state, LspInstallState::Checking))
        .count();
    if checking_count > 0 || (snapshot.probing && !snapshot.has_resolved_paths()) {
        return lookup("lsp-mgr-status-checking");
    }
    let installed_count = snapshot
        .entries
        .iter()
        .filter(|entry| matches!(entry.state, LspInstallState::Installed(_)))
        .count();
    if installed_count > 0 {
        return lookup_count("lsp-mgr-master-ready", installed_count as i64);
    }
    if !snapshot.entries.is_empty() {
        return lookup("lsp-mgr-master-enabled");
    }
    let disabled_settings = lookup("settings-lsp-disabled");
    let trimmed = fallback_label.trim();
    // Reject stale English "Disabled" fallback labels so zh-CN never leaks raw English.
    if !trimmed.is_empty()
        && !trimmed.eq_ignore_ascii_case("disabled")
        && trimmed != disabled_mgr
        && trimmed != disabled_settings
    {
        return trimmed.to_owned();
    }
    lookup("lsp-mgr-master-enabled")
}

/// Applies a fixed width override to the currently open container so table columns stay aligned.
pub(crate) fn apply_fixed_width(writer: &mut SlotWriter, width_px: f32) {
    if let Some(ov) = crate::workbench_app::input::splitters::layout_override_fixed_w(width_px) {
        writer.set_layout_override(ov);
    }
}

/// Emits a fixed-width aligned status badge backed by `kpui::kit::StatusBadge`.
///
/// Preserves the existing `provenance_badge` visual style and `104px` column wrapper while
/// upgrading accessibility metadata to `SemanticRole::StatusBar` with explicit tone and value.
pub(crate) fn emit_status_badge(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    a11y_label: &str,
    status_text: &str,
    status_fg: StyleId,
    tone: StatusBadgeTone,
) {
    let s = &context.styles.shell.settings;
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_width(writer, STATUS_COL_WIDTH_PX);
    StatusBadge::new(status_text)
        .with_tone(tone)
        .with_a11y_name(a11y_label)
        .with_a11y_value(status_text)
        .emit(writer, node.child(1), s.provenance_badge, status_fg);
    writer.end();
}

/// Emits one aligned table column header cell with fixed width.
pub(crate) fn emit_header_col(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    width_px: f32,
    label: &str,
) {
    writer.begin_container(node, context.styles.shell.frame.fit_row);
    apply_fixed_width(writer, width_px);
    writer.text_styled(node.child(1), context.styles.text.muted, label);
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::strip_verbatim_prefix;
    use kode_lsp::LspCatalogEntry;
    use std::path::{Path, PathBuf};

    fn entry_with_state(server_name: &'static str, state: LspInstallState) -> LspCatalogEntry {
        LspCatalogEntry {
            server_name,
            display_label: server_name,
            primary_language: "rust",
            languages: &["rust"],
            executables: &[],
            install_argv: &[],
            install_hint: "",
            section: Some("Languages"),
            enabled: true,
            state,
        }
    }

    #[test]
    fn strip_verbatim_prefix_handles_drive_unc_slash_and_plain_paths() {
        assert_eq!(
            strip_verbatim_prefix(r"\\?\C:\Users\dev\.cargo\bin\rustfmt.exe"),
            r"C:\Users\dev\.cargo\bin\rustfmt.exe"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\server\share\tools\gopls.exe"),
            r"\\server\share\tools\gopls.exe"
        );
        assert_eq!(
            strip_verbatim_prefix("//?/C:/tools/ruff.exe"),
            "C:/tools/ruff.exe"
        );
        assert_eq!(
            strip_verbatim_prefix("//?/UNC/nas/bin/clangd.exe"),
            r"\\nas/bin/clangd.exe"
        );
        assert_eq!(
            strip_verbatim_prefix("/usr/local/bin/rust-analyzer"),
            "/usr/local/bin/rust-analyzer"
        );
        assert_eq!(
            format_display_path(Path::new(r"\\?\C:\bin\gofmt.exe")),
            r"C:\bin\gofmt.exe"
        );
    }

    #[test]
    fn derive_lsp_master_status_tracks_off_checking_ready_running_and_enabled() {
        use crate::workbench_app::i18n::{tr_count_in, tr_in};
        use kode_core::i18n::LocaleId;

        let en = |enabled: bool, fb: &str, snap: &LspManagerSnapshot| {
            derive_lsp_master_status_with(
                enabled,
                fb,
                snap,
                |k| tr_in(LocaleId::EnUs, k),
                |k, c| tr_count_in(LocaleId::EnUs, k, c),
            )
        };
        let zh = |enabled: bool, fb: &str, snap: &LspManagerSnapshot| {
            derive_lsp_master_status_with(
                enabled,
                fb,
                snap,
                |k| tr_in(LocaleId::ZhCn, k),
                |k, c| tr_count_in(LocaleId::ZhCn, k, c),
            )
        };
        let off_snap = LspManagerSnapshot {
            entries: vec![entry_with_state("rust-analyzer", LspInstallState::Disabled)],
            ..LspManagerSnapshot::default()
        };
        assert_eq!(en(false, "Running: rust-analyzer", &off_snap), "Disabled");

        let probing_snap = LspManagerSnapshot {
            entries: vec![entry_with_state("rust-analyzer", LspInstallState::Checking)],
            ..LspManagerSnapshot::default()
        };
        assert_eq!(en(true, "Disabled", &probing_snap), "Checking…");

        let probing_flag = LspManagerSnapshot {
            probing: true,
            ..LspManagerSnapshot::default()
        };
        assert_eq!(en(true, "Disabled", &probing_flag), "Checking…");

        let ready_snap = LspManagerSnapshot {
            entries: vec![
                entry_with_state(
                    "rust-analyzer",
                    LspInstallState::Installed(PathBuf::from("rust-analyzer.exe")),
                ),
                entry_with_state("gopls", LspInstallState::NotInstalled),
            ],
            ..LspManagerSnapshot::default()
        };
        assert_eq!(en(true, "Disabled", &ready_snap), "Ready (1 installed)");

        let running_snap = LspManagerSnapshot {
            entries: vec![
                entry_with_state(
                    "rust-analyzer",
                    LspInstallState::Running(PathBuf::from("rust-analyzer.exe")),
                ),
                entry_with_state(
                    "gopls",
                    LspInstallState::Running(PathBuf::from("gopls.exe")),
                ),
            ],
            ..LspManagerSnapshot::default()
        };
        assert_eq!(en(true, "Disabled", &running_snap), "2 running");

        let all_missing_snap = LspManagerSnapshot {
            entries: vec![entry_with_state("gopls", LspInstallState::NotInstalled)],
            ..LspManagerSnapshot::default()
        };
        assert_eq!(en(true, "Disabled", &all_missing_snap), "Enabled");

        let empty_snap = LspManagerSnapshot::default();
        assert_eq!(en(true, "Disabled", &empty_snap), "Enabled");

        assert_eq!(zh(false, "Disabled", &off_snap), "已禁用");
        assert_eq!(zh(true, "Disabled", &probing_snap), "检测中…");
        assert_eq!(zh(true, "Disabled", &ready_snap), "就绪（已安装 1 个）");
        assert_eq!(zh(true, "Disabled", &running_snap), "运行中 (2)");
        assert_eq!(zh(true, "Disabled", &all_missing_snap), "已启用");
        assert_eq!(zh(true, "Disabled", &empty_snap), "已启用");
    }
}
