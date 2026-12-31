// @author kongweiguang
#![deny(unsafe_code)]

//! Right-hand detail pane for Settings -> Plugins (`Overview` and `Additional Info` tabs).

use kode_core::plugins::{PluginContribution, PluginDescriptor, PluginLifecycleStatus, PluginSource};
use kpui::kit::{StatusBadge, StatusBadgeTone};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::super::common::RenderContext;
use super::super::route;
use super::settings_tab;
use super::state::PluginDetailTab;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;

/// Emits the right-hand detail pane synchronized strictly to the selected visible plugin.
pub(super) fn emit_detail_pane(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    desc: Option<&PluginDescriptor>,
    active_tab: PluginDetailTab,
) {
    let ps = &context.styles.shell.settings.plugins;
    writer.container(node, ps.detail_col, |writer| {
        let Some(desc) = desc else {
            emit_empty_detail(writer, context, node.child(1));
            return;
        };
        emit_detail_header(writer, context, node.child(10), desc);
        let has_settings = settings_tab::has_plugin_settings(desc);
        let effective_tab = if active_tab == PluginDetailTab::Settings && !has_settings {
            PluginDetailTab::Overview
        } else {
            active_tab
        };
        emit_tab_bar(writer, context, node.child(20), effective_tab, has_settings);
        writer.container(node.child(30), ps.detail_body, |writer| match effective_tab {
            PluginDetailTab::Overview => emit_overview(writer, context, node.child(31), desc),
            PluginDetailTab::Settings => {
                settings_tab::emit_settings_tab(writer, context, node.child(33), desc);
            }
            PluginDetailTab::AdditionalInfo => emit_info(writer, context, node.child(32), desc),
        });
    });
}

fn emit_empty_detail(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let ps = &context.styles.shell.settings.plugins;
    writer.container(node, ps.detail_body, |writer| {
        writer.text_styled(
            node.child(1),
            context.styles.text.muted,
            &tr("settings-plugins-empty"),
        );
        writer.text_styled(
            node.child(2),
            context.styles.text.dim,
            &tr("settings-search-empty-hint"),
        );
        if let Some(snap) = context.plugin_snapshot {
            if let Some(dir) = snap.user_plugins_dir.as_deref() {
                writer.text_styled(
                    node.child(3),
                    context.styles.text.dim,
                    &kode_core::format_display_path(dir),
                );
            }
            if let Some(ws_dir) = snap.workspace_plugins_dir.as_deref()
                && snap.workspace_plugins_dir_exists
            {
                writer.text_styled(
                    node.child(4),
                    context.styles.text.dim,
                    &kode_core::format_display_path(ws_dir),
                );
            }
        }
    });
}

fn emit_detail_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    desc: &PluginDescriptor,
) {
    let s = &context.styles.shell.settings;
    let ps = &s.plugins;
    let author_text = if desc.manifest.author.is_empty() {
        if matches!(desc.source, PluginSource::Builtin) {
            tr("settings-plugins-builtin-tag")
        } else {
            tr("settings-plugins-no-author")
        }
    } else {
        desc.manifest.author.clone()
    };

    writer.container(node, ps.detail_header, |writer| {
        writer.text_styled(node.child(1), ps.detail_title, &desc.manifest.name);
        writer.text_styled(node.child(2), ps.detail_author, &author_text);
        writer.container(node.child(3), ps.detail_actions, |writer| {
            let is_err = matches!(desc.status, PluginLifecycleStatus::Error(_));
            if !is_err {
                let btn_label = tr(if desc.enabled {
                    "settings-plugins-disable"
                } else {
                    "settings-plugins-enable"
                });
                let btn_style = if desc.enabled {
                    s.action_btn
                } else {
                    s.action_btn_primary
                };
                let btn_fg = if desc.enabled {
                    context.styles.text.body
                } else {
                    context.styles.text.white
                };
                let btn = node.child(4);
                writer.begin_container(btn, btn_style);
                writer.on_click(route(context, plugin_actions::PLUGIN_TOGGLE_SELECTED));
                writer.a11y(SemanticRole::Button, &btn_label);
                writer.text_styled(btn.child(1), btn_fg, &btn_label);
                writer.end();
            }
            writer.text_styled(
                node.child(5),
                context.styles.text.muted,
                &desc.manifest.version,
            );
        });
    });
}

fn emit_tab_bar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    active_tab: PluginDetailTab,
    show_settings: bool,
) {
    let ps = &context.styles.shell.settings.plugins;
    writer.container(node, ps.tab_bar, |writer| {
        emit_tab(
            writer,
            context,
            node.child(1),
            &tr("settings-plugins-tab-overview"),
            active_tab == PluginDetailTab::Overview,
            plugin_actions::PLUGIN_TAB_OVERVIEW,
        );
        if show_settings {
            emit_tab(
                writer,
                context,
                node.child(3),
                &tr("settings-title"),
                active_tab == PluginDetailTab::Settings,
                plugin_actions::PLUGIN_TAB_SETTINGS,
            );
        }
        emit_tab(
            writer,
            context,
            node.child(2),
            &tr("settings-plugins-tab-info"),
            active_tab == PluginDetailTab::AdditionalInfo,
            plugin_actions::PLUGIN_TAB_INFO,
        );
    });
}

fn emit_tab(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    raw_action: u64,
) {
    let ps = &context.styles.shell.settings.plugins;
    writer.begin_container(node, if active { ps.tab_active } else { ps.tab });
    writer.on_click(route(context, raw_action));
    writer.a11y(SemanticRole::Tab, label);
    writer.a11y_value(if active { "selected" } else { "unselected" });
    writer.text_styled(node.child(1), context.styles.text.inherit, label);
    writer.end();
}

fn emit_overview(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    desc: &PluginDescriptor,
) {
    let ps = &context.styles.shell.settings.plugins;
    let body = if desc.manifest.description.is_empty() {
        tr("settings-plugins-no-description")
    } else {
        desc.manifest.description.clone()
    };
    writer.text_styled(node.child(1), ps.detail_text, &body);

    if !desc.manifest.contributions.is_empty() {
        writer.text_styled(
            node.child(2),
            ps.detail_heading,
            &tr("settings-plugins-features"),
        );
        let groups = group_contributions(&desc.manifest.contributions);
        for (idx, (cat_key, items)) in groups.iter().enumerate() {
            let line = format!("• {}: {}", tr(cat_key), items.join(", "));
            writer.text_styled(node.child(10 + idx as u64), ps.detail_text, &line);
        }
    }

    if !desc.diagnostics.is_empty() {
        writer.text_styled(
            node.child(40),
            context.styles.text.error,
            &desc.diagnostics.join("\n"),
        );
    } else if let Some(snap) = context.plugin_snapshot
        && !snap.diagnostics.is_empty()
    {
        writer.text_styled(
            node.child(40),
            context.styles.text.warn,
            &snap.diagnostics.join("\n"),
        );
    }
}

fn emit_info(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    desc: &PluginDescriptor,
) {
    let s = &context.styles.shell.settings;
    let ps = &s.plugins;

    writer.text_styled(
        node.child(1),
        ps.detail_heading,
        &tr("settings-plugins-capabilities"),
    );
    if desc.manifest.capabilities.is_empty() {
        writer.text_styled(
            node.child(2),
            context.styles.text.dim,
            &tr("settings-plugins-caps-none"),
        );
    } else {
        writer.container(node.child(3), ps.detail_meta_row, |writer| {
            for (idx, cap) in desc.manifest.capabilities.iter().take(6).enumerate() {
                let label = cap.as_str();
                let (tone, fg) = if cap.is_declarative_safe() {
                    (StatusBadgeTone::Success, context.styles.text.body)
                } else {
                    (StatusBadgeTone::Warning, context.styles.text.warn)
                };
                StatusBadge::new(label)
                    .with_tone(tone)
                    .with_a11y_name(label)
                    .with_a11y_value(label)
                    .emit(writer, node.child(10 + idx as u64), s.provenance_badge, fg);
            }
        });
    }

    writer.text_styled(
        node.child(20),
        ps.detail_heading,
        &tr("settings-plugins-contributions"),
    );
    if desc.manifest.contributions.is_empty() {
        writer.text_styled(
            node.child(21),
            context.styles.text.dim,
            &tr("settings-plugins-no-contributions"),
        );
    } else {
        for (idx, (cat_key, items)) in group_contributions(&desc.manifest.contributions)
            .iter()
            .enumerate()
        {
            writer.text_styled(
                node.child(30 + idx as u64),
                ps.detail_text,
                &format!("{}: {}", tr(cat_key), items.join(" · ")),
            );
        }
    }

    writer.text_styled(
        node.child(50),
        ps.detail_heading,
        &tr("settings-plugins-folder"),
    );
    let folder = desc.root_dir.as_deref().map_or_else(
        || tr("settings-plugins-builtin-tag"),
        kode_core::format_display_path,
    );
    writer.text_styled(node.child(51), context.styles.text.dim, &folder);
    writer.text_styled(
        node.child(52),
        context.styles.text.dim,
        &format!("ID: {}", desc.manifest.id),
    );
}

fn group_contributions(items: &[PluginContribution]) -> Vec<(&'static str, Vec<String>)> {
    let mut cmds = Vec::new();
    let mut panels = Vec::new();
    let mut status = Vec::new();
    let mut menus = Vec::new();
    let mut langs = Vec::new();
    let mut lsps = Vec::new();
    let mut fmts = Vec::new();
    let mut themes = Vec::new();
    let mut secs = Vec::new();
    for item in items {
        match item {
            PluginContribution::Command { title, .. } => cmds.push(title.clone()),
            PluginContribution::Panel { title, .. } => panels.push(title.clone()),
            PluginContribution::StatusBarItem { text, .. } => status.push(text.clone()),
            PluginContribution::ContextMenuItem { title, .. } => menus.push(title.clone()),
            PluginContribution::Language { display_name, .. } => langs.push(display_name.clone()),
            PluginContribution::LspServer { display_label, .. } => lsps.push(display_label.clone()),
            PluginContribution::Formatter { display_label, .. } => fmts.push(display_label.clone()),
            PluginContribution::Theme { label, .. } => themes.push(label.clone()),
            PluginContribution::SettingsSection { title, .. } => secs.push(title.clone()),
        }
    }
    [
        ("settings-plugins-cat-commands", cmds),
        ("settings-plugins-cat-panels", panels),
        ("settings-plugins-cat-statusbar", status),
        ("settings-plugins-cat-menus", menus),
        ("settings-plugins-cat-languages", langs),
        ("settings-plugins-cat-lsp", lsps),
        ("settings-plugins-cat-formatters", fmts),
        ("settings-plugins-cat-themes", themes),
        ("settings-plugins-cat-settings", secs),
    ]
    .into_iter()
    .filter(|(_, list)| !list.is_empty())
    .collect()
}
