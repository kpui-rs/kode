// @author kongweiguang
#![deny(unsafe_code)]

//! Language Servers settings page with master toggle, status pills, and installer.
//!
//! Uses absolute `crate::` paths so Gate 7 can mount this module directly under
//! `emit/overlays/settings.rs` without changing any rendering logic.

use kode_core::i18n::ArgValue;
use kode_lsp::{LspCatalogEntry, LspInstallState};
use kpui::kit::{SettingsRow, SettingsRowStyles, StatusBadge, StatusBadgeTone};
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::catalog_display::{
    ACTION_COL_WIDTH_PX, STATUS_COL_WIDTH_PX, SWITCH_COL_WIDTH_PX, apply_fixed_width,
    derive_lsp_master_status, emit_header_col, emit_status_badge, format_display_path,
};
use crate::workbench_app::emit::common::{RenderContext, command_action, text_button};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::services::lsp_manager::LspManagerSnapshot;

/// Optional bound actions wired by the host dialog when interactive controls are enabled.
#[derive(Clone, Default)]
pub(crate) struct LspPageCallbacks {
    pub(crate) toggle_master: Option<BoundAction>,
    pub(crate) refresh: Option<BoundAction>,
    pub(crate) cancel_install: Option<BoundAction>,
    pub(crate) language_toggles: Vec<(&'static str, BoundAction)>,
    pub(crate) server_installs: Vec<(&'static str, BoundAction)>,
    pub(crate) server_restarts: Vec<(&'static str, BoundAction)>,
}

impl LspPageCallbacks {
    fn toggle_for(&self, language_id: &str) -> Option<BoundAction> {
        self.language_toggles
            .iter()
            .find(|(lang, _)| *lang == language_id)
            .map(|(_, action)| *action)
    }

    fn install_for(&self, server_name: &str) -> Option<BoundAction> {
        self.server_installs
            .iter()
            .find(|(name, _)| *name == server_name)
            .map(|(_, action)| *action)
    }

    fn restart_for(&self, server_name: &str) -> Option<BoundAction> {
        self.server_restarts
            .iter()
            .find(|(name, _)| *name == server_name)
            .map(|(_, action)| *action)
    }
}

/// Read-only view data consumed by [`emit_lsp_page`].
pub(crate) struct LspPageView<'a> {
    pub(crate) master_enabled: bool,
    pub(crate) status_label: &'a str,
    pub(crate) snapshot: &'a LspManagerSnapshot,
}

/// Drop-in wrapper matching `(writer, context, node)` for tests and standalone verification.
///
/// Production Settings uses [`emit_live`] with the cached non-blocking
/// `LspProbeService::snapshot()` so the UI thread never probes `PATH` per frame.
#[cfg(test)]
pub(crate) fn emit_lsp_page_default(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let settings = context.shell.settings.settings_view();
    let lang_cfg =
        crate::workbench_app::shell_state::lsp_config::LspLanguageConfig::hydrate_from_jsonc(
            &settings.jsonc_source,
        );
    let entries = kode_lsp::probe_catalog_live(
        settings.lsp_enabled,
        &[],
        &lang_cfg.disabled_languages,
    )
    .into_iter()
    .filter(|entry| kode_lsp::PRIMARY_LSP_SERVERS.contains(&entry.server_name))
    .collect();
    let snapshot = LspManagerSnapshot {
        entries,
        resolved_paths: Vec::new(),
        probing: false,
        active_install: None,
        last_message: None,
    };
    let view = LspPageView {
        master_enabled: settings.lsp_enabled,
        status_label: &context.shell.settings.lsp_status_label,
        snapshot: &snapshot,
    };
    let callbacks = LspPageCallbacks {
        toggle_master: Some(command_action(context, Command::SettingsToggleLspEnabled)),
        ..LspPageCallbacks::default()
    };
    emit_lsp_page(writer, context, node, &view, &callbacks);
}

/// Emits Settings -> Language Servers from the cached non-blocking probe snapshot.
///
/// Overlays draft `lsp.enabled` and `lsp.disabledLanguages` locally so toggles preview
/// immediately while remaining reversible on Cancel and without probing `PATH` during emit.
pub(crate) fn emit_live(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    use crate::workbench_app::messages::settings_h3::settings_draft as actions;
    let settings = context.shell.settings.settings_view();
    let lang_cfg =
        crate::workbench_app::shell_state::lsp_config::LspLanguageConfig::hydrate_from_jsonc(
            &settings.jsonc_source,
        );
    let mut snapshot = context
        .lsp_manager_snapshot
        .cloned()
        .unwrap_or_default();
    for entry in &mut snapshot.entries {
        let lang_enabled = !entry
            .languages
            .iter()
            .all(|lang| lang_cfg.disabled_languages.contains(*lang));
        entry.enabled = lang_enabled;
        if matches!(entry.state, LspInstallState::Installing) {
            continue;
        }
        if !settings.lsp_enabled || !lang_enabled {
            entry.state = LspInstallState::Disabled;
        } else if matches!(entry.state, LspInstallState::Disabled) {
            entry.state = LspManagerSnapshot::resolved_state_from(&snapshot.resolved_paths, entry.server_name);
        }
    }
    let mut language_toggles = Vec::with_capacity(kode_lsp::PRIMARY_LSP_SERVERS.len());
    let mut server_installs = Vec::with_capacity(kode_lsp::PRIMARY_LSP_SERVERS.len());
    let mut server_restarts = Vec::with_capacity(kode_lsp::PRIMARY_LSP_SERVERS.len());
    for (idx, &server_name) in kode_lsp::PRIMARY_LSP_SERVERS.iter().enumerate() {
        let offset = idx as u64;
        if let Some(spec) = kode_lsp::BUILTIN_SERVERS
            .iter()
            .find(|spec| spec.server_name == server_name)
            && let Some(&primary_lang) = spec.languages.first()
        {
            language_toggles.push((
                primary_lang,
                super::route(context, actions::LSP_TOGGLE_LANG_BASE + offset),
            ));
        }
        server_installs.push((
            server_name,
            super::route(context, actions::LSP_INSTALL_BASE + offset),
        ));
        server_restarts.push((
            server_name,
            super::route(context, actions::LSP_RESTART_BASE + offset),
        ));
    }
    let view = LspPageView {
        master_enabled: settings.lsp_enabled,
        status_label: &context.shell.settings.lsp_status_label,
        snapshot: &snapshot,
    };
    let callbacks = LspPageCallbacks {
        toggle_master: Some(command_action(context, Command::SettingsToggleLspEnabled)),
        refresh: Some(super::route(context, actions::LSP_REFRESH)),
        cancel_install: Some(super::route(context, actions::LSP_CANCEL_INSTALL)),
        language_toggles,
        server_installs,
        server_restarts,
    };
    emit_lsp_page(writer, context, node, &view, &callbacks);
}

/// Emits the complete Language Servers page with master toggle and server table.
pub(crate) fn emit_lsp_page(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    view: &LspPageView<'_>,
    callbacks: &LspPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    let f = &s.form;
    writer.container(node.child(10), s.section_card, |writer| {
        writer.container(node.child(10).child(1), f.section_header_row, |writer| {
            writer.text_styled(node.child(10).child(1).child(1), f.section_title, &tr("lsp-mgr-title"));
            writer.container(node.child(10).child(1).child(2), f.section_rule, |_| {});
        });
        emit_master_row(writer, context, node.child(11), view, callbacks);
        emit_status_summary_row(writer, context, node.child(12), view, callbacks);
        if !view.master_enabled {
            writer.text_styled(node.child(13), s.setting_desc, &tr("lsp-mgr-lightweight-note"));
        }
    });
    if let Some(active) = &view.snapshot.active_install {
        emit_install_banner(writer, context, node.child(15), active, callbacks);
    }
    writer.container(node.child(20), s.section_card, |writer| {
        emit_table_header(writer, context, node.child(21));
        writer.container(node.child(22), context.styles.shell.controls.menu_separator, |_| {});
        for (idx, entry) in view.snapshot.entries.iter().enumerate() {
            emit_server_row(writer, context, node.child(100 + idx as u64), entry, view.master_enabled, callbacks);
        }
    });
}

fn emit_master_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    view: &LspPageView<'_>,
    callbacks: &LspPageCallbacks,
) {
    let f = &context.styles.shell.settings.form;
    let title = tr("lsp-mgr-enable-title");
    let desc = tr("lsp-mgr-enable-desc");
    writer.begin_container(node, context.styles.shell.settings.grid_col);
    writer.a11y(SemanticRole::Region, &title);
    let row_key = node.child(10);
    writer.begin_container(row_key, f.checkbox_row);
    if let Some(action) = callbacks.toggle_master {
        writer.on_click(action);
    }
    writer.a11y(SemanticRole::CheckBox, &title);
    writer.a11y_value(if view.master_enabled { "ON" } else { "OFF" });
    emit_check_box(writer, context, row_key.child(1), view.master_enabled);
    writer.text_styled(row_key.child(2), f.checkbox_label, &title);
    writer.end();
    writer.container(node.child(11), f.form_desc_indent, |writer| {
        writer.text_styled(node.child(11).child(1), f.form_desc, &desc);
    });
    writer.end();
}

fn emit_check_box(writer: &mut SlotWriter, context: &RenderContext<'_>, key: NodeKey, on: bool) {
    let f = &context.styles.shell.settings.form;
    writer.container(key, if on { f.checkbox_box_on } else { f.checkbox_box_off }, |writer| {
        if on {
            writer.icon_source(key.child(1), crate::icons::KodeIcon::Check.source(), context.styles.text.white);
        }
    });
}

fn emit_status_summary_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    view: &LspPageView<'_>,
    callbacks: &LspPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    let live_status = derive_lsp_master_status(
        view.master_enabled,
        view.status_label,
        view.snapshot,
    );
    let tone = master_status_tone(view.master_enabled, view.snapshot);
    // Use `setting_row` (FitContent height) so the 28px Refresh button is never clipped by 22px `quota_row`.
    writer.container(node, s.setting_row, |writer| {
        StatusBadge::new(&live_status)
            .with_tone(tone)
            .with_a11y_name("LSP master status")
            .with_a11y_value(&live_status)
            .emit(
                writer,
                node.child(1),
                context.styles.shell.frame.fit_row,
                context.styles.text.muted,
            );
        if let Some(action) = callbacks.refresh {
            text_button(
                writer,
                node.child(2),
                s.action_btn,
                &tr("lsp-mgr-refresh"),
                context.styles.text.body,
                action,
            );
        }
    });
}

fn master_status_tone(master_enabled: bool, snapshot: &LspManagerSnapshot) -> StatusBadgeTone {
    if !master_enabled {
        return StatusBadgeTone::Neutral;
    }
    if snapshot.entries.iter().any(|e| matches!(e.state, LspInstallState::Running(_) | LspInstallState::Installed(_))) {
        StatusBadgeTone::Success
    } else if snapshot.probing || snapshot.entries.iter().any(|e| matches!(e.state, LspInstallState::Checking)) {
        StatusBadgeTone::Accent
    } else {
        StatusBadgeTone::Neutral
    }
}

fn emit_install_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    active: &crate::workbench_app::services::lsp_manager::ActiveInstallSnapshot,
    callbacks: &LspPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    writer.container(node, s.section_card, |writer| {
        let heading = if active.running {
            kode_core::i18n::t_args(
                "lsp-mgr-install-active",
                &[("target", ArgValue::Str(&active.target))],
            )
        } else if let Some(err) = &active.error {
            kode_core::i18n::t_args(
                "lsp-mgr-install-failed",
                &[
                    ("target", ArgValue::Str(&active.target)),
                    ("detail", ArgValue::Str(err)),
                ],
            )
        } else {
            kode_core::i18n::t_args(
                "lsp-mgr-install-ok",
                &[("target", ArgValue::Str(&active.target))],
            )
        };
        // Use `setting_row` (FitContent height) so the 28px Cancel button is never clipped.
        writer.container(node.child(1), s.setting_row, |writer| {
            writer.text_styled(node.child(2), context.styles.text.body, &heading);
            if active.running
                && let Some(cancel) = callbacks.cancel_install
            {
                text_button(
                    writer,
                    node.child(3),
                    s.action_btn,
                    &tr("lsp-mgr-action-cancel"),
                    context.styles.text.body,
                    cancel,
                );
            }
        });
        if !active.recent_lines.is_empty() {
            writer.text_styled(
                node.child(4),
                context.styles.text.dim,
                &active.recent_lines.join("\n"),
            );
        }
    });
}

fn emit_table_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = &context.styles.shell.settings;
    let lang_server_hdr = format!(
        "{} / {}",
        tr("lsp-mgr-col-language"),
        tr("lsp-mgr-col-server")
    );
    writer.container(node, s.quota_row, |writer| {
        writer.text_styled(node.child(1), context.styles.text.muted, &lang_server_hdr);
        writer.container(node.child(2), s.header_group, |writer| {
            emit_header_col(writer, context, node.child(3), STATUS_COL_WIDTH_PX, &tr("lsp-mgr-col-status"));
            writer.begin_container(node.child(5), context.styles.shell.frame.fit_row);
            apply_fixed_width(writer, SWITCH_COL_WIDTH_PX);
            writer.end();
            emit_header_col(writer, context, node.child(4), ACTION_COL_WIDTH_PX, &tr("lsp-mgr-col-action"));
        });
    });
}

fn emit_server_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    entry: &LspCatalogEntry,
    master_enabled: bool,
    callbacks: &LspPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    let (status_key, status_fg, status_tone) = status_presentation(&entry.state, context);
    let status_text = tr(status_key);
    let status_a11y = format!("{} status", entry.display_label);
    let detail = match &entry.state {
        LspInstallState::Installed(path) | LspInstallState::Running(path) => {
            format!("{} ({})", entry.server_name, format_display_path(path))
        }
        LspInstallState::Error(err) => format!("{} — {err}", entry.server_name),
        _ => entry.server_name.to_owned(),
    };
    let row_styles = SettingsRowStyles::uniform(s.setting_row)
        .with_label_column(s.setting_text_col)
        .with_title(context.styles.text.body)
        .with_description(s.setting_desc)
        .with_control_slot(s.header_group);
    SettingsRow::new(entry.display_label)
        .with_description(detail)
        .emit(writer, node, row_styles, |writer| {
            emit_status_badge(writer, context, node.child(5), &status_a11y, &status_text, status_fg, status_tone);
            let on = master_enabled && entry.enabled;
            let a11y_label = kode_core::i18n::t_args(
                "lsp-mgr-toggle-language",
                &[("label", ArgValue::Str(entry.display_label))],
            );
            writer.begin_container(node.child(7), context.styles.shell.frame.fit_row);
            // Match the header's reserved switch column so Status badges align strictly vertically.
            apply_fixed_width(writer, SWITCH_COL_WIDTH_PX);
            if let Some(action) = callbacks.toggle_for(entry.primary_language) {
                writer.on_click(action);
            }
            writer.a11y(SemanticRole::CheckBox, &a11y_label);
            writer.a11y_value(if on { "ON" } else { "OFF" });
            writer.begin_container(node.child(7).child(0), context.styles.shell.frame.fit_row);
            apply_fixed_width(writer, 6.0);
            writer.end();
            emit_check_box(writer, context, node.child(7).child(1), on);
            writer.end();
            writer.begin_container(node.child(8), context.styles.shell.frame.fit_row);
            apply_fixed_width(writer, ACTION_COL_WIDTH_PX);
            emit_row_action_button(writer, context, node.child(8).child(1), entry, callbacks);
            writer.end();
        });
}

fn emit_row_action_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    entry: &LspCatalogEntry,
    callbacks: &LspPageCallbacks,
) {
    let s = &context.styles.shell.settings;
    match &entry.state {
        LspInstallState::Installing => {
            if let Some(cancel) = callbacks.cancel_install {
                text_button(
                    writer,
                    node,
                    s.action_btn,
                    &tr("lsp-mgr-action-cancel"),
                    context.styles.text.body,
                    cancel,
                );
            }
        }
        LspInstallState::Running(_) | LspInstallState::Installed(_) => {
            if let Some(restart) = callbacks.restart_for(entry.server_name) {
                text_button(
                    writer,
                    node,
                    s.action_btn,
                    &tr("lsp-mgr-action-restart"),
                    context.styles.text.body,
                    restart,
                );
            }
        }
        LspInstallState::NotInstalled | LspInstallState::Error(_) => {
            if entry.can_auto_install() {
                if let Some(install) = callbacks.install_for(entry.server_name) {
                    text_button(
                        writer,
                        node,
                        s.action_btn_primary,
                        &tr("lsp-mgr-action-install"),
                        context.styles.text.white,
                        install,
                    );
                } else {
                    writer.text_styled(node, context.styles.text.dim, &tr("lsp-mgr-action-manual"));
                }
            } else {
                writer.text_styled(node, context.styles.text.dim, &tr("lsp-mgr-action-manual"));
            }
        }
        LspInstallState::Disabled | LspInstallState::Checking => {}
    }
}

fn status_presentation(
    state: &LspInstallState,
    context: &RenderContext<'_>,
) -> (&'static str, kpui::prelude::StyleId, StatusBadgeTone) {
    match state {
        LspInstallState::Disabled => ("lsp-mgr-status-disabled", context.styles.text.dim, StatusBadgeTone::Neutral),
        LspInstallState::Checking => ("lsp-mgr-status-checking", context.styles.text.muted, StatusBadgeTone::Accent),
        LspInstallState::NotInstalled => ("lsp-mgr-status-not-installed", context.styles.text.warn, StatusBadgeTone::Warning),
        LspInstallState::Installed(_) => ("lsp-mgr-status-installed", context.styles.text.body, StatusBadgeTone::Success),
        LspInstallState::Running(_) => ("lsp-mgr-status-running", context.styles.text.accent, StatusBadgeTone::Success),
        LspInstallState::Installing => ("lsp-mgr-status-installing", context.styles.text.accent, StatusBadgeTone::Accent),
        LspInstallState::Error(_) => ("lsp-mgr-status-error", context.styles.text.error, StatusBadgeTone::Danger),
    }
}
