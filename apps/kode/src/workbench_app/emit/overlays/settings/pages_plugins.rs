// @author kongweiguang
#![deny(unsafe_code)]

//! Two-column master-detail Settings -> Plugins manager with collapsible groups and header tools.

#[path = "pages_plugins/detail.rs"]
mod detail;
#[path = "pages_plugins/popover.rs"]
pub(crate) mod popover;
#[path = "pages_plugins/settings_tab.rs"]
pub(crate) mod settings_tab;
#[path = "pages_plugins/state.rs"]
pub(crate) mod state;

use kode_core::i18n::ArgValue;
use kode_core::plugins::{PluginDescriptor, PluginLifecycleStatus, PluginSource};
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::chrome;
use super::route;
use super::widgets::active_search_query;
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::layout::settings_styles::PLUGIN_TILE_COUNT;
use crate::workbench_app::emit::common::{RenderContext, command_action, icon_button_a11y};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_draft_plugins as plugin_actions;
use crate::workbench_app::messages::settings_h3::settings_draft as draft_actions;
use crate::workbench_app::services::plugin_service::PluginServiceSnapshot;
use state::{PluginFunnelFilter, visible_plugins};

/// Emits the Plugins top bar (`Plugins` + inline search w/ funnel + `[Reload]` + gear + history).
///
/// Preserves the history control `NodeKey` (`node.child(2).child(1/2)`) shared with other pages.
pub(super) fn emit_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let s = &context.styles.shell.settings;
    let ps = &s.plugins;
    let view = state::view_state();
    let nav = context
        .shell
        .settings
        .draft_session
        .as_ref()
        .map(|session| &session.navigation);

    writer.container(node, ps.header_bar, |writer| {
        writer.container(node.child(1), ps.header_left, |writer| {
            writer.text_styled(
                node.child(1).child(1),
                s.breadcrumb_page,
                &tr("settings-page-plugins"),
            );
            emit_inline_search(writer, context, node.child(1).child(2), view.funnel_filter);
        });
        writer.container(node.child(2), ps.header_right, |writer| {
            let reload = node.child(2).child(10);
            let reload_label = tr("settings-plugins-reload-short");
            writer.begin_container(reload, s.action_btn);
            writer.on_click(route(context, plugin_actions::PLUGIN_RELOAD));
            writer.a11y(SemanticRole::Button, &tr("settings-plugins-reload"));
            writer.text_styled(reload.child(1), context.styles.text.body, &reload_label);
            writer.end();

            let gear = node.child(2).child(11);
            writer.begin_container(
                gear,
                if view.gear_menu_open {
                    ps.gear_btn_open
                } else {
                    ps.gear_btn
                },
            );
            writer.on_click(route(context, plugin_actions::PLUGIN_TOGGLE_GEAR_MENU));
            writer.a11y(SemanticRole::Button, &tr("settings-plugins-gear-a11y"));
            writer.icon_source(
                gear.child(1),
                KodeIcon::Settings.source(),
                context.styles.text.body,
            );
            writer.end();

            chrome::history_button(
                writer,
                context,
                node.child(2).child(1),
                KodeIcon::ArrowLeft,
                &tr("settings-history-back"),
                nav.is_some_and(|n| n.cursor > 0),
                draft_actions::BACK,
            );
            chrome::history_button(
                writer,
                context,
                node.child(2).child(2),
                KodeIcon::ArrowRight,
                &tr("settings-history-forward"),
                nav.is_some_and(|n| n.cursor + 1 < n.history.len()),
                draft_actions::FORWARD,
            );
        });
    });
}

fn emit_inline_search(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    funnel: PluginFunnelFilter,
) {
    let ps = &context.styles.shell.settings.plugins;
    let settings = &context.shell.settings;
    let box_style = if settings.search_focused {
        ps.search_box_active
    } else {
        ps.search_box
    };
    writer.begin_container(node, box_style);
    writer.on_click(command_action(context, Command::SettingsFocusSearch));
    writer.a11y(SemanticRole::TextBox, &tr("settings-plugins-search-a11y"));
    writer.icon_source(
        node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.dim,
    );
    let visible_query = active_search_query(context);
    let placeholder = tr("settings-plugins-search-placeholder");
    let display = if visible_query.is_empty() {
        placeholder.as_str()
    } else {
        visible_query
    };
    let fg = if visible_query.is_empty() {
        context.styles.text.dim
    } else if settings.search_select_all {
        context.styles.text.accent
    } else {
        context.styles.text.body
    };
    writer.container(node.child(2), ps.search_text_wrap, |writer| {
        writer.text_styled(node.child(2).child(1), fg, display);
    });
    if !visible_query.is_empty() {
        icon_button_a11y(
            writer,
            node.child(3),
            context.styles.shell.controls.header_icon_button,
            KodeIcon::Close,
            context.styles.text.dim,
            command_action(context, Command::SettingsClearSearch),
            (SemanticRole::Button, &tr("settings-clear-search")),
        );
    }
    let mode_label = tr(funnel.label_key());
    let funnel_a11y = tr_args(
        "settings-plugins-filter-cycle-a11y",
        &[("mode", ArgValue::Str(&mode_label))],
    );
    let funnel_active = funnel != PluginFunnelFilter::All;
    let funnel_btn = node.child(4);
    writer.begin_container(
        funnel_btn,
        if funnel_active {
            ps.funnel_btn_active
        } else {
            ps.funnel_btn
        },
    );
    writer.on_click(route(context, plugin_actions::PLUGIN_CYCLE_FILTER));
    writer.a11y(SemanticRole::Button, &funnel_a11y);
    writer.icon_source(
        funnel_btn.child(1),
        KodeIcon::Sliders.source(),
        if funnel_active {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        },
    );
    writer.end();
    writer.end();
}

/// Emits the two-column master-detail Plugins workspace filling the entire right pane.
pub(super) fn emit_live(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let default_snap = PluginServiceSnapshot::default();
    let snap = context.plugin_snapshot.unwrap_or(&default_snap);
    let view = state::view_state();
    let query = active_search_query(context);
    let visible = visible_plugins(snap, query, view.funnel_filter);
    let selected = resolve_selected(snap, &visible);
    let active_id = selected.map(|desc| desc.manifest.id.as_str());

    let installed: Vec<&PluginDescriptor> = visible
        .iter()
        .copied()
        .filter(|d| !matches!(d.source, PluginSource::Builtin))
        .collect();
    let bundled: Vec<&PluginDescriptor> = visible
        .iter()
        .copied()
        .filter(|d| matches!(d.source, PluginSource::Builtin))
        .collect();

    let s = &context.styles.shell.settings;
    let ps = &s.plugins;
    writer.container(node.child(10), ps.split_row, |writer| {
        writer.container(node.child(20), ps.master_col, |writer| {
            emit_master_list(
                writer,
                context,
                node.child(20),
                snap,
                &installed,
                &bundled,
                active_id,
                view,
            );
        });
        writer.container(node.child(25), s.pane_divider, |_| {});
        detail::emit_detail_pane(writer, context, node.child(30), selected, view.detail_tab);
    });
}

/// Resolves the active detail plugin strictly within `visible`, falling back to its first row.
pub(super) fn resolve_selected<'a>(
    snap: &'a PluginServiceSnapshot,
    visible: &[&'a PluginDescriptor],
) -> Option<&'a PluginDescriptor> {
    snap.selected_descriptor()
        .filter(|desc| visible.iter().any(|v| v.manifest.id == desc.manifest.id))
        .or_else(|| visible.first().copied())
}

#[allow(clippy::too_many_arguments, reason = "Cohesive master-list render helper")]
fn emit_master_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    snap: &PluginServiceSnapshot,
    installed: &[&PluginDescriptor],
    bundled: &[&PluginDescriptor],
    active_id: Option<&str>,
    view: state::PluginViewState,
) {
    let ps = &context.styles.shell.settings.plugins;
    writer.container(node.child(1), ps.master_scroll, |writer| {
        if installed.is_empty() && bundled.is_empty() {
            writer.container(node.child(2), ps.detail_body, |writer| {
                writer.text_styled(
                    node.child(2).child(1),
                    context.styles.text.body,
                    &tr("settings-plugins-empty"),
                );
                writer.text_styled(
                    node.child(2).child(2),
                    context.styles.text.dim,
                    &tr("settings-search-empty-hint"),
                );
            });
            return;
        }
        let max_rows = visible_master_capacity(context.viewport.height.0);
        let skip = context.shell.w6.settings_body_scroll;
        let mut emitted = 0_usize;
        let mut cursor = 0_usize;

        if !installed.is_empty() {
            emit_group_header(
                writer,
                context,
                node.child(10),
                &tr("settings-plugins-group-installed"),
                installed.len(),
                view.installed_expanded,
                plugin_actions::PLUGIN_TOGGLE_INSTALLED_GROUP,
            );
            if view.installed_expanded {
                for desc in installed {
                    if cursor >= skip && emitted < max_rows {
                        emit_plugin_row(writer, context, node, snap, desc, active_id);
                        emitted += 1;
                    }
                    cursor += 1;
                }
            }
        }
        if !bundled.is_empty() {
            emit_group_header(
                writer,
                context,
                node.child(20),
                &tr("settings-plugins-group-bundled"),
                bundled.len(),
                view.bundled_expanded,
                plugin_actions::PLUGIN_TOGGLE_BUNDLED_GROUP,
            );
            if view.bundled_expanded {
                for desc in bundled {
                    if cursor >= skip && emitted < max_rows {
                        emit_plugin_row(writer, context, node, snap, desc, active_id);
                        emitted += 1;
                    }
                    cursor += 1;
                }
            }
        }
    });
}

fn visible_master_capacity(viewport_h: f32) -> usize {
    let body_h = super::scroll::content_viewport_height(kpui::prelude::Size::new(
        kpui::prelude::Px(1280.0),
        kpui::prelude::Px(viewport_h),
    ));
    (((body_h - 68.0).max(52.0)) / 52.0).floor().max(1.0) as usize
}

fn emit_group_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    title: &str,
    count: usize,
    expanded: bool,
    raw_action: u64,
) {
    let ps = &context.styles.shell.settings.plugins;
    let action_label = tr(if expanded {
        "settings-plugins-group-collapse"
    } else {
        "settings-plugins-group-expand"
    });
    writer.container(node, ps.group_header, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.header_group,
            |writer| {
                writer.text_styled(node.child(1).child(1), ps.group_title, title);
                writer.text_styled(
                    node.child(1).child(2),
                    context.styles.text.dim,
                    &count.to_string(),
                );
            },
        );
        let toggle = node.child(2);
        writer.begin_container(toggle, ps.group_toggle);
        writer.on_click(route(context, raw_action));
        writer.a11y(SemanticRole::Button, &format!("{action_label} {title}"));
        writer.text_styled(toggle.child(1), context.styles.text.muted, &action_label);
        writer.icon_source(
            toggle.child(2),
            if expanded {
                KodeIcon::ChevronUp.source()
            } else {
                KodeIcon::ChevronDown.source()
            },
            context.styles.text.muted,
        );
        writer.end();
    });
}

fn emit_plugin_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    snap: &PluginServiceSnapshot,
    desc: &PluginDescriptor,
    active_id: Option<&str>,
) {
    let Some(raw_idx) = snap
        .descriptors
        .iter()
        .position(|d| d.manifest.id == desc.manifest.id)
    else {
        return;
    };
    let s = &context.styles.shell.settings;
    let ps = &s.plugins;
    let selected = active_id == Some(desc.manifest.id.as_str());
    let row_key = parent.child(100 + raw_idx as u64);
    let author = if desc.manifest.author.is_empty() {
        tr("settings-plugins-builtin-tag")
    } else {
        desc.manifest.author.clone()
    };
    let meta = format!("{}  {}", desc.manifest.version, author);
    let (tile_style, icon) = plugin_badge(desc.manifest.id.as_str(), ps);

    writer.container(row_key, ps.row_pad, |writer| {
        let card = row_key.child(1);
        writer.begin_container(
            card,
            if selected {
                ps.row_card_selected
            } else {
                ps.row_card
            },
        );
        writer.on_click(route(
            context,
            plugin_actions::PLUGIN_SELECT_BASE + (raw_idx as u64).min(63),
        ));
        writer.a11y(SemanticRole::ListItem, &desc.manifest.name);

        writer.container(card.child(1), tile_style, |writer| {
            writer.icon_source(card.child(1).child(1), icon.source(), ps.tile_icon);
        });
        writer.container(card.child(2), ps.row_text_col, |writer| {
            writer.text_styled(card.child(2).child(1), ps.row_title, &desc.manifest.name);
            writer.text_styled(card.child(2).child(2), ps.row_meta, &meta);
            if matches!(desc.status, PluginLifecycleStatus::Error(_))
                || !desc.diagnostics.is_empty()
            {
                let err_text = desc.diagnostics.first().map_or_else(
                    || tr("settings-plugins-status-error"),
                    |msg| msg.clone(),
                );
                writer.text_styled(card.child(2).child(3), ps.row_error, &err_text);
            }
        });
        if !matches!(desc.status, PluginLifecycleStatus::Error(_)) {
            let toggle = card.child(3);
            let toggle_a11y = tr_args(
                "settings-plugins-toggle-a11y",
                &[("name", ArgValue::Str(&desc.manifest.name))],
            );
            writer.begin_container(
                toggle,
                if desc.enabled {
                    s.switch_track_on
                } else {
                    s.switch_track_off
                },
            );
            writer.on_click(route(
                context,
                plugin_actions::PLUGIN_TOGGLE_BASE + (raw_idx as u64).min(63),
            ));
            writer.a11y(SemanticRole::ToggleButton, &toggle_a11y);
            writer.a11y_value(if desc.enabled { "ON" } else { "OFF" });
            writer.begin_container(toggle.child(1), s.switch_knob);
            writer.end();
            writer.end();
        }
        writer.end();
    });
}

fn plugin_badge(
    id: &str,
    ps: &crate::workbench_app::chrome::layout::settings_styles::PluginPageStyles,
) -> (kpui::prelude::StyleId, KodeIcon) {
    let icon = if id.contains("explorer") {
        KodeIcon::Project
    } else if id.contains("git") {
        KodeIcon::GitBranch
    } else if id.contains("terminal") {
        KodeIcon::Terminal
    } else if id.contains("preview") || id.contains("markdown") {
        KodeIcon::Preview
    } else if id.contains("search") {
        KodeIcon::Search
    } else if id.contains("lsp") || id.contains("lang") {
        KodeIcon::Code
    } else {
        KodeIcon::Plugins
    };
    let hash = id
        .bytes()
        .fold(0_usize, |acc, b| acc.wrapping_mul(31).wrapping_add(usize::from(b)));
    (ps.tile_styles[hash % PLUGIN_TILE_COUNT], icon)
}
