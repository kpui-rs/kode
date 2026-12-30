// @author kongweiguang
#![deny(unsafe_code)]

//! Live Settings -> Plugins manager with filter chips, enable/disable switches, and detail card.

use kode_core::i18n::ArgValue;
use kode_core::plugins::{PluginContribution, PluginDescriptor, PluginLifecycleStatus, PluginSource};
use kpui::kit::{StatusBadge, StatusBadgeTone};
use kpui::prelude::{NodeKey, Px, SemanticRole, Size, SlotWriter};
use std::ops::Range;

use super::scroll;
use super::widgets::{active_search_query, section_card, segmented_selector};
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::ui_scale_metrics;
use crate::workbench_app::emit::common::{RenderContext, spacer, text_button};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::services::plugin_service::{PluginFilterTab, PluginServiceSnapshot};

const BOTTOM_CLEARANCE_PX: f32 = 12.0;

/// Emits the live Plugins manager page backed by `context.plugin_snapshot`.
///
/// Selection is always resolved inside the currently filtered `visible` slice so switching filter
/// chips or applying a live Settings search can never leave a stale detail card on screen.
pub(super) fn emit_live(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let default_snap = PluginServiceSnapshot::default();
    let snap = context.plugin_snapshot.unwrap_or(&default_snap);
    let query = active_search_query(context);
    let visible = snap.filtered_descriptors(query);
    let selected = resolve_selected(snap, &visible);
    let active_id = selected.map(|desc| desc.manifest.id.as_str());
    let selected_pos = active_id
        .and_then(|id| visible.iter().position(|d| d.manifest.id.as_str() == id));
    let ui_px = context.shell.settings.settings_view().v5.ui_font_size;
    let max_rows = visible_row_window(context.viewport, ui_px, selected);
    let window = visible_window(
        visible.len(),
        max_rows,
        context.shell.w6.settings_body_scroll,
        selected_pos,
    );

    emit_toolbar_card(writer, context, node.child(10), snap, visible.len());
    emit_plugin_list_card(writer, context, node.child(20), snap, &visible, window, active_id);
    if let Some(desc) = selected {
        emit_detail_card(writer, context, node.child(30), desc);
    }
    emit_bottom_clearance(writer, node.child(40), context.styles.shell.settings.grid_col);
}

/// Resolves the active detail plugin strictly within `visible`, falling back to its first row.
///
/// Reuses `PluginServiceSnapshot::selected_descriptor` so the service API stays active without
/// allowing a filtered-out plugin to leak into the detail card.
pub(super) fn resolve_selected<'a>(
    snap: &'a PluginServiceSnapshot,
    visible: &[&'a PluginDescriptor],
) -> Option<&'a PluginDescriptor> {
    snap.selected_descriptor()
        .filter(|desc| visible.iter().any(|v| v.manifest.id == desc.manifest.id))
        .or_else(|| visible.first().copied())
}

/// Computes how many plugin rows fit above the detail card and footer clearance.
fn visible_row_window(
    viewport: Size<Px>,
    ui_font_size: u8,
    selected: Option<&PluginDescriptor>,
) -> usize {
    let m = ui_scale_metrics(ui_font_size);
    let viewport_h = scroll::content_viewport_height(viewport);
    let text_h = (f32::from(m.ui_font_px) + 5.0).max(18.0);
    let section_overhead =
        scroll::SECTION_PAD_Y * 2.0 + scroll::SECTION_TITLE_H + scroll::SECTION_SEP_H + scroll::GAP * 2.0;
    let toolbar_h = section_overhead + m.settings_quota_row_height_px + scroll::GAP + text_h;
    let detail_h = selected.map_or(0.0, |desc| {
        let extra_lines = usize::from(!desc.manifest.description.is_empty())
            + usize::from(!desc.manifest.contributions.is_empty())
            + usize::from(!desc.diagnostics.is_empty());
        let body_h = m.settings_quota_row_height_px * 2.0
            + scroll::GAP
            + extra_lines as f32 * (text_h + scroll::GAP);
        section_overhead + body_h + scroll::GAP
    });
    let detail_gap = if selected.is_some() { scroll::GAP } else { 0.0 };
    let reserved = scroll::CONTENT_PAD_Y * 2.0
        + BOTTOM_CLEARANCE_PX
        + toolbar_h
        + scroll::GAP
        + detail_h
        + detail_gap;
    let list_budget = (viewport_h - reserved - scroll::SECTION_PAD_Y * 2.0).max(0.0);
    let row_slot = m.settings_row_height_px + scroll::GAP;
    (((list_budget + scroll::GAP) / row_slot).floor() as usize).max(1)
}

/// Computes the in-flow row slice, keeping the selected row visible before the user scrolls.
pub(super) fn visible_window(
    total: usize,
    max_rows: usize,
    scroll_row: usize,
    selected_pos: Option<usize>,
) -> Range<usize> {
    if total == 0 {
        return 0..0;
    }
    let window_len = max_rows.max(1).min(total);
    let max_start = total - window_len;
    let start = if scroll_row == 0 {
        selected_pos
            .map_or(0, |pos| pos.saturating_sub(window_len - 1))
            .min(max_start)
    } else {
        scroll_row.min(max_start)
    };
    start..(start + window_len)
}

/// Reserves explicit bottom breathing room so the last card never touches the footer divider.
fn emit_bottom_clearance(writer: &mut SlotWriter, node: NodeKey, style: kpui::prelude::StyleId) {
    writer.begin_container(node, style);
    if let Ok(ov) = kpui::types::LayoutOverride::new_checked(
        0.0,
        BOTTOM_CLEARANCE_PX,
        0.0,
        0.0,
        kpui::types::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.end();
}

fn emit_toolbar_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    snap: &PluginServiceSnapshot,
    visible_count: usize,
) {
    let s = &context.styles.shell.settings;
    section_card(
        writer,
        context,
        node,
        &tr("settings-plugins-manager-title"),
        |writer| {
            writer.container(node.child(10), s.quota_row, |writer| {
                let filters = [
                    (
                        tr("settings-plugins-filter-all"),
                        snap.filter == PluginFilterTab::All,
                        super::route(context, plugin_actions::PLUGIN_FILTER_ALL),
                    ),
                    (
                        tr("settings-plugins-filter-installed"),
                        snap.filter == PluginFilterTab::Installed,
                        super::route(context, plugin_actions::PLUGIN_FILTER_INSTALLED),
                    ),
                    (
                        tr("settings-plugins-filter-builtin"),
                        snap.filter == PluginFilterTab::Builtin,
                        super::route(context, plugin_actions::PLUGIN_FILTER_BUILTIN),
                    ),
                    (
                        tr("settings-plugins-filter-user"),
                        snap.filter == PluginFilterTab::User,
                        super::route(context, plugin_actions::PLUGIN_FILTER_USER),
                    ),
                ];
                let refs: Vec<(&str, bool, kpui::prelude::BoundAction)> = filters
                    .iter()
                    .map(|(label, active, action)| (label.as_str(), *active, *action))
                    .collect();
                segmented_selector(writer, context, node.child(11), &refs);
                spacer(writer, context, node.child(12));
                text_button(
                    writer,
                    node.child(13),
                    s.action_btn,
                    &tr("settings-plugins-reload"),
                    context.styles.text.body,
                    super::route(context, plugin_actions::PLUGIN_RELOAD),
                );
                text_button(
                    writer,
                    node.child(14),
                    s.action_btn,
                    &tr("settings-plugins-open-folder"),
                    context.styles.text.body,
                    super::route(context, plugin_actions::PLUGIN_OPEN_FOLDER),
                );
            });
            let active_count = snap.descriptors.iter().filter(|d| d.enabled).count();
            let mut summary = tr_args(
                "settings-plugins-summary",
                &[
                    ("count", ArgValue::Int(visible_count as i64)),
                    ("items", ArgValue::Int(active_count as i64)),
                ],
            );
            summary.push_str(&format!(" · gen {}", snap.generation));
            if let Some(dir) = snap.user_plugins_dir.as_deref() {
                summary.push_str(&format!(" · {}", kode_core::format_display_path(dir)));
            }
            if let Some(ws_dir) = snap.workspace_plugins_dir.as_deref()
                && ws_dir.is_dir()
            {
                summary.push_str(&format!(" · {}", kode_core::format_display_path(ws_dir)));
            }
            writer.text_styled(node.child(15), context.styles.text.dim, &summary);
            if !snap.diagnostics.is_empty() {
                let diag = snap.diagnostics.join(" | ");
                writer.text_styled(node.child(16), context.styles.text.warn, &diag);
            }
        },
    );
}

fn emit_plugin_list_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    snap: &PluginServiceSnapshot,
    visible: &[&PluginDescriptor],
    window: Range<usize>,
    active_id: Option<&str>,
) {
    let s = &context.styles.shell.settings;
    writer.container(node, s.section_card, |writer| {
        if visible.is_empty() {
            writer.text_styled(
                node.child(1),
                context.styles.text.body,
                &tr("settings-plugins-empty"),
            );
            writer.text_styled(
                node.child(2),
                context.styles.text.dim,
                &tr("settings-search-empty-hint"),
            );
            return;
        }
        for list_pos in window {
            let desc = visible[list_pos];
            let Some(raw_idx) = snap
                .descriptors
                .iter()
                .position(|d| d.manifest.id == desc.manifest.id)
            else {
                continue;
            };
            let selected = active_id == Some(desc.manifest.id.as_str());
            emit_plugin_row(
                writer,
                context,
                node.child(100 + list_pos as u64),
                desc,
                raw_idx,
                selected,
            );
        }
    });
}

fn emit_plugin_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    desc: &PluginDescriptor,
    raw_idx: usize,
    selected: bool,
) {
    let s = &context.styles.shell.settings;
    let row_style = if selected {
        s.setting_row_highlighted
    } else {
        s.setting_row
    };
    let (badge_key, tone, badge_fg) = source_badge(&desc.source, &desc.status, context);
    let badge_text = tr(badge_key);
    let title = format!("{}  v{}", desc.manifest.name, desc.manifest.version);
    let subtitle = if desc.manifest.description.is_empty() {
        desc.manifest.id.as_str().to_owned()
    } else {
        desc.manifest.description.clone()
    };

    writer.begin_container(row, row_style);
    writer.on_click(super::route(
        context,
        plugin_actions::PLUGIN_SELECT_BASE + (raw_idx as u64).min(63),
    ));
    writer.a11y(SemanticRole::ListItem, &desc.manifest.name);

    writer.icon_source(
        row.child(1),
        KodeIcon::Plugins.source(),
        if desc.enabled {
            context.styles.text.accent
        } else {
            context.styles.text.dim
        },
    );
    writer.container(row.child(2), s.setting_text_col, |writer| {
        writer.text_styled(row.child(3), context.styles.text.body, &title);
        writer.text_styled(row.child(4), s.setting_desc, &subtitle);
    });
    StatusBadge::new(&badge_text)
        .with_tone(tone)
        .with_a11y_name(&badge_text)
        .with_a11y_value(&badge_text)
        .emit(writer, row.child(5), s.provenance_badge, badge_fg);

    if !matches!(desc.status, PluginLifecycleStatus::Error(_)) {
        let toggle_track = if desc.enabled {
            s.switch_track_on
        } else {
            s.switch_track_off
        };
        let toggle_a11y = tr_args(
            "settings-plugins-toggle-a11y",
            &[("name", ArgValue::Str(&desc.manifest.name))],
        );
        writer.begin_container(row.child(6), toggle_track);
        writer.on_click(super::route(
            context,
            plugin_actions::PLUGIN_TOGGLE_BASE + (raw_idx as u64).min(63),
        ));
        writer.a11y(SemanticRole::ToggleButton, &toggle_a11y);
        writer.a11y_value(if desc.enabled { "ON" } else { "OFF" });
        writer.begin_container(row.child(6).child(1), s.switch_knob);
        writer.end();
        writer.end();
    }
    writer.end();
}

fn emit_detail_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    desc: &PluginDescriptor,
) {
    let s = &context.styles.shell.settings;
    let heading = format!("{} ({})", desc.manifest.name, desc.manifest.id);
    section_card(writer, context, node, &heading, |writer| {
        if !desc.manifest.description.is_empty() {
            writer.text_styled(
                node.child(10),
                context.styles.text.body,
                &desc.manifest.description,
            );
        }
        let author_text = if desc.manifest.author.is_empty() {
            "-".to_owned()
        } else {
            desc.manifest.author.clone()
        };
        writer.container(node.child(11), s.quota_row, |writer| {
            writer.text_styled(
                node.child(12),
                context.styles.text.muted,
                &tr("settings-plugins-author"),
            );
            writer.text_styled(node.child(13), context.styles.text.body, &author_text);
        });
        let caps_summary = if desc.manifest.capabilities.is_empty() {
            tr("settings-plugins-caps-none")
        } else {
            desc.manifest
                .capabilities
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let has_privileged = desc
            .manifest
            .capabilities
            .iter()
            .any(|c| !c.is_declarative_safe());
        writer.container(node.child(14), s.quota_row, |writer| {
            writer.text_styled(
                node.child(15),
                context.styles.text.muted,
                &tr("settings-plugins-capabilities"),
            );
            StatusBadge::new(&caps_summary)
                .with_tone(if has_privileged {
                    StatusBadgeTone::Warning
                } else {
                    StatusBadgeTone::Success
                })
                .with_a11y_name(&caps_summary)
                .with_a11y_value(&caps_summary)
                .emit(
                    writer,
                    node.child(16),
                    s.provenance_badge,
                    if has_privileged {
                        context.styles.text.warn
                    } else {
                        context.styles.text.body
                    },
                );
        });
        if !desc.manifest.contributions.is_empty() {
            let contribs = summarize_contributions(&desc.manifest.contributions);
            writer.text_styled(
                node.child(17),
                context.styles.text.muted,
                &format!("{}: {}", tr("settings-plugins-contributions"), contribs),
            );
        }
        if !desc.diagnostics.is_empty() {
            writer.text_styled(
                node.child(18),
                context.styles.text.error,
                &desc.diagnostics.join("\n"),
            );
        }
    });
}

fn source_badge(
    source: &PluginSource,
    status: &PluginLifecycleStatus,
    context: &RenderContext<'_>,
) -> (&'static str, StatusBadgeTone, kpui::prelude::StyleId) {
    if matches!(status, PluginLifecycleStatus::Error(_)) {
        return (
            "settings-plugins-status-error",
            StatusBadgeTone::Danger,
            context.styles.text.error,
        );
    }
    match source {
        PluginSource::Builtin => (
            "settings-plugins-status-builtin",
            StatusBadgeTone::Neutral,
            context.styles.text.muted,
        ),
        PluginSource::UserDir(_) => (
            "settings-plugins-status-user",
            StatusBadgeTone::Success,
            context.styles.text.accent,
        ),
        PluginSource::WorkspaceDir(_) => (
            "settings-plugins-status-workspace",
            StatusBadgeTone::Warning,
            context.styles.text.warn,
        ),
    }
}

fn summarize_contributions(items: &[PluginContribution]) -> String {
    items
        .iter()
        .map(|item| match item {
            PluginContribution::Command { title, .. } => format!("Command({title})"),
            PluginContribution::Panel { title, .. } => format!("Panel({title})"),
            PluginContribution::StatusBarItem { text, .. } => format!("StatusBar({text})"),
            PluginContribution::ContextMenuItem { title, .. } => format!("Menu({title})"),
            PluginContribution::Language { display_name, .. } => format!("Language({display_name})"),
            PluginContribution::LspServer { display_label, .. } => format!("LSP({display_label})"),
            PluginContribution::Formatter { display_label, .. } => format!("Formatter({display_label})"),
            PluginContribution::Theme { label, .. } => format!("Theme({label})"),
            PluginContribution::SettingsSection { title, .. } => format!("Settings({title})"),
        })
        .collect::<Vec<_>>()
        .join(" · ")
}
