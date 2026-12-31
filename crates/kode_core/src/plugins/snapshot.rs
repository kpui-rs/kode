// @author kongweiguang
#![deny(unsafe_code)]

//! Contribution snapshot materialization and `WorkbenchContributions` publication helpers.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::contributions::{
    LanguageContribution, PanelContribution, StatusbarContribution, WorkbenchContributions,
};
use crate::services::{Contribution, ContributionError, ContributionKind, OwnerId};

use super::discovery::resolve_confined_plugin_path;
use super::proxy::{
    ActivePluginCommand, ActivePluginContextMenuItem, ActivePluginFormatter, ActivePluginLanguage,
    ActivePluginLspServer, ActivePluginPanel, ActivePluginSettingsSection,
    ActivePluginStatusBarItem, ActivePluginTheme, PluginContributionSnapshot,
};
use super::types::{PluginContribution, PluginDescriptor};

/// Canonical prefix distinguishing live cross-plugin contribution conflict warnings.
pub(super) const CONTRIBUTION_CONFLICT_PREFIX: &str = "warning: contribution conflict ";

/// Builds a flat immutable contribution snapshot from all active descriptors with
/// deterministic precedence (`WorkspaceDir > UserDir > Builtin`, then lexicographical plugin ID).
///
/// Clears previously attached conflict warnings on every descriptor before recomputing fresh
/// diagnostics so disabling a winning plugin promotes shadowed contributions immediately.
pub(super) fn rebuild_snapshot_and_conflicts(
    generation: u64,
    descriptors: &mut [PluginDescriptor],
) -> (PluginContributionSnapshot, Vec<String>) {
    for desc in descriptors.iter_mut() {
        desc.diagnostics
            .retain(|msg| !msg.starts_with(CONTRIBUTION_CONFLICT_PREFIX));
    }

    let mut active_indices: Vec<usize> = descriptors
        .iter()
        .enumerate()
        .filter(|(_, desc)| desc.enabled && desc.status.is_active())
        .map(|(idx, _)| idx)
        .collect();
    active_indices.sort_by(|&a, &b| {
        let da = &descriptors[a];
        let db = &descriptors[b];
        Reverse(da.source.precedence())
            .cmp(&Reverse(db.source.precedence()))
            .then_with(|| da.manifest.id.cmp(&db.manifest.id))
            .then_with(|| a.cmp(&b))
    });

    let mut snap = PluginContributionSnapshot {
        generation,
        ..PluginContributionSnapshot::default()
    };
    let mut claimed: BTreeMap<String, String> = BTreeMap::new();
    let mut conflict_diagnostics = Vec::new();

    for idx in active_indices {
        let pid = descriptors[idx].manifest.id.as_str().to_owned();
        let contrib_len = descriptors[idx].manifest.contributions.len();
        let mut local_warnings = Vec::new();
        for c_idx in 0..contrib_len {
            let (kind, cid) = contribution_identity(&descriptors[idx].manifest.contributions[c_idx]);
            let key = format!("{kind}:{cid}");
            if let Some(winner) = claimed.get(&key) {
                let msg = format!(
                    "{CONTRIBUTION_CONFLICT_PREFIX}({kind} `{cid}`): plugin `{pid}` shadowed by `{winner}`"
                );
                conflict_diagnostics.push(msg.clone());
                local_warnings.push(msg);
                continue;
            }
            claimed.insert(key, pid.clone());
            let desc = &descriptors[idx];
            push_contribution(&mut snap, desc, &desc.manifest.contributions[c_idx]);
        }
        descriptors[idx].diagnostics.extend(local_warnings);
    }

    snap.status_bar_items
        .sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.id.cmp(&b.id)));
    snap.context_menu_items
        .sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
    (snap, conflict_diagnostics)
}

/// Builds a snapshot without mutating descriptor diagnostics (used during initial seeding).
pub(super) fn build_contribution_snapshot(
    generation: u64,
    descriptors: &[PluginDescriptor],
) -> PluginContributionSnapshot {
    let mut cloned = descriptors.to_vec();
    rebuild_snapshot_and_conflicts(generation, &mut cloned).0
}

fn contribution_identity(contrib: &PluginContribution) -> (&'static str, &str) {
    match contrib {
        PluginContribution::Command { id, .. } => ("command", id.as_str()),
        PluginContribution::Panel { id, .. } => ("panel", id.as_str()),
        PluginContribution::StatusBarItem { id, .. } => ("statusbar", id.as_str()),
        PluginContribution::ContextMenuItem { id, .. } => ("menu", id.as_str()),
        PluginContribution::Language { id, .. } => ("language", id.as_str()),
        PluginContribution::LspServer { server_name, .. } => ("lsp", server_name.as_str()),
        PluginContribution::Formatter { formatter_id, .. } => ("formatter", formatter_id.as_str()),
        PluginContribution::Theme { id, .. } => ("theme", id.as_str()),
        PluginContribution::SettingsSection { id, .. } => ("settings", id.as_str()),
    }
}

fn push_contribution(
    snap: &mut PluginContributionSnapshot,
    desc: &PluginDescriptor,
    contrib: &PluginContribution,
) {
    let pid = &desc.manifest.id;
    match contrib {
        PluginContribution::Command { id, title, category, icon, when_expr, keywords } => {
            snap.commands.push(ActivePluginCommand {
                plugin_id: pid.clone(), id: id.clone(), title: title.clone(),
                category: category.clone(), icon: icon.clone(),
                when_expr: when_expr.clone(), keywords: keywords.clone(),
            });
        }
        PluginContribution::Panel { id, title, icon_id, default_slot, order, closable } => {
            snap.panels.push(ActivePluginPanel {
                plugin_id: pid.clone(), id: id.clone(), title: title.clone(),
                icon_id: icon_id.clone(), default_slot: *default_slot,
                order: *order, closable: *closable,
            });
        }
        PluginContribution::StatusBarItem { id, text, tooltip, alignment, priority, command_id, hideable } => {
            snap.status_bar_items.push(ActivePluginStatusBarItem {
                plugin_id: pid.clone(), id: id.clone(), text: text.clone(),
                tooltip: tooltip.clone(), alignment: *alignment, priority: *priority,
                command_id: command_id.clone(), hideable: *hideable,
            });
        }
        PluginContribution::ContextMenuItem { id, menu, command_id, title, group, order, when_expr } => {
            snap.context_menu_items.push(ActivePluginContextMenuItem {
                plugin_id: pid.clone(), id: id.clone(), menu: *menu,
                command_id: command_id.clone(), title: title.clone(),
                group: group.clone(), order: *order, when_expr: when_expr.clone(),
            });
        }
        PluginContribution::Language { id, display_name, extensions, file_names, line_comments, block_comment, tab_size, syntax_query_path } => {
            let resolved = syntax_query_path
                .as_deref()
                .zip(desc.root_dir.as_deref())
                .and_then(|(rel, root)| resolve_confined_plugin_path(root, rel).ok());
            snap.languages.push(ActivePluginLanguage {
                plugin_id: pid.clone(), id: id.clone(), display_name: display_name.clone(),
                extensions: extensions.clone(), file_names: file_names.clone(),
                line_comments: line_comments.clone(), block_comment: block_comment.clone(),
                tab_size: *tab_size, syntax_query_path: resolved,
            });
        }
        PluginContribution::LspServer { server_name, display_label, languages, executables, args, install_hint, config_section } => {
            snap.lsp_servers.push(ActivePluginLspServer {
                plugin_id: pid.clone(), server_name: server_name.clone(),
                display_label: display_label.clone(), languages: languages.clone(),
                executables: executables.clone(), args: args.clone(),
                install_hint: install_hint.clone(), config_section: config_section.clone(),
            });
        }
        PluginContribution::Formatter { formatter_id, display_label, languages, executable, args, stdin_mode } => {
            snap.formatters.push(ActivePluginFormatter {
                plugin_id: pid.clone(), formatter_id: formatter_id.clone(),
                display_label: display_label.clone(), languages: languages.clone(),
                executable: executable.clone(), args: args.clone(), stdin_mode: stdin_mode.clone(),
            });
        }
        PluginContribution::Theme { id, label, path } => {
            let resolved_path = desc
                .root_dir
                .as_deref()
                .and_then(|root| resolve_confined_plugin_path(root, path).ok());
            snap.themes.push(ActivePluginTheme {
                plugin_id: pid.clone(), id: id.clone(), label: label.clone(),
                path: path.clone(), resolved_path,
            });
        }
        PluginContribution::SettingsSection { id, title, fields } => {
            snap.settings_sections.push(ActivePluginSettingsSection {
                plugin_id: pid.clone(), id: id.clone(), title: title.clone(), fields: fields.clone(),
            });
        }
    }
}

/// Publishes active plugin panels, statusbar items, and languages into `WorkbenchContributions`.
pub(super) fn publish_to_workbench(
    snap: &PluginContributionSnapshot,
    hub: &WorkbenchContributions,
) -> Result<(), ContributionError> {
    let owner = OwnerId::new(2);
    publish_panels(snap, hub, owner)?;
    publish_status_items(snap, hub, owner)?;
    publish_languages(snap, hub, owner)
}

fn publish_panels(
    snap: &PluginContributionSnapshot,
    hub: &WorkbenchContributions,
    owner: OwnerId,
) -> Result<(), ContributionError> {
    let existing = hub.panel_snapshot();
    let had_plugin = existing
        .contributions()
        .iter()
        .any(|c| c.key().starts_with("plugin."));
    if snap.panels.is_empty() && !had_plugin {
        return Ok(());
    }
    let panel_gen = existing.generation();
    let mut merged: Vec<_> = existing
        .contributions()
        .iter()
        .filter(|c| !c.key().starts_with("plugin."))
        .cloned()
        .collect();
    merged.extend(snap.panels.iter().map(|p| {
        Contribution::new(
            format!("plugin.{}.panel.{}", p.plugin_id, p.id),
            owner,
            ContributionKind::DockPreset,
            false,
            PanelContribution {
                id: format!("{}:{}", p.plugin_id, p.id),
                title_key: p.title.clone(),
                icon_id: p.icon_id.clone(),
                default_slot: p.default_slot,
                order: p.order,
                closable: p.closable,
            },
        )
    }));
    hub.publish_panels(panel_gen, merged).map(|_| ())
}

fn publish_status_items(
    snap: &PluginContributionSnapshot,
    hub: &WorkbenchContributions,
    owner: OwnerId,
) -> Result<(), ContributionError> {
    let existing = hub.statusbar_snapshot();
    let had_plugin = existing
        .contributions()
        .iter()
        .any(|c| c.key().starts_with("plugin."));
    if snap.status_bar_items.is_empty() && !had_plugin {
        return Ok(());
    }
    let sb_gen = existing.generation();
    let mut merged: Vec<_> = existing
        .contributions()
        .iter()
        .filter(|c| !c.key().starts_with("plugin."))
        .cloned()
        .collect();
    merged.extend(snap.status_bar_items.iter().map(|item| {
        Contribution::new(
            format!("plugin.{}.status.{}", item.plugin_id, item.id),
            owner,
            ContributionKind::DockPreset,
            false,
            StatusbarContribution {
                id: format!("{}:{}", item.plugin_id, item.id),
                text_key: item.text.clone(),
                tooltip_key: item.tooltip.clone(),
                alignment: item.alignment,
                priority: item.priority,
                command_id: item.command_id.clone(),
                hideable: item.hideable,
            },
        )
    }));
    hub.publish_statusbar(sb_gen, merged).map(|_| ())
}

fn publish_languages(
    snap: &PluginContributionSnapshot,
    hub: &WorkbenchContributions,
    owner: OwnerId,
) -> Result<(), ContributionError> {
    let existing = hub.language_snapshot();
    let had_plugin = existing
        .contributions()
        .iter()
        .any(|c| c.key().starts_with("plugin."));
    if snap.languages.is_empty() && !had_plugin {
        return Ok(());
    }
    let lang_gen = existing.generation();
    let mut merged: Vec<_> = existing
        .contributions()
        .iter()
        .filter(|c| !c.key().starts_with("plugin."))
        .cloned()
        .collect();
    merged.extend(snap.languages.iter().map(|lang| {
        Contribution::new(
            format!("plugin.{}.lang.{}", lang.plugin_id, lang.id),
            owner,
            ContributionKind::LanguageDefinition,
            false,
            LanguageContribution {
                id: lang.id.clone(),
                display_name: lang.display_name.clone(),
                extensions: lang.extensions.clone(),
                file_names: lang.file_names.clone(),
                line_comments: lang.line_comments.clone(),
                block_comment: lang.block_comment.clone(),
                tab_size: lang.tab_size,
                lsp_server: None,
                lsp_args: Vec::new(),
                lsp_auto_start: false,
                lsp_config_section: None,
                syntax_query_path: lang
                    .syntax_query_path
                    .as_ref()
                    .map(|p| p.display().to_string()),
            },
        )
    }));
    hub.publish_languages(lang_gen, merged).map(|_| ())
}
