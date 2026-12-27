// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style Settings tree, history header, scrollable pages, and fixed action footer.

#[allow(
    dead_code,
    reason = "Retained legacy render helpers support existing settings integrations"
)]
mod backdrop_row;
#[allow(
    dead_code,
    reason = "Retained legacy render helpers support existing settings integrations"
)]
mod editor_extra_rows;
mod pages_editor;
#[allow(
    dead_code,
    reason = "Retained legacy render helpers support existing settings integrations"
)]
mod pages_extra;
#[allow(
    dead_code,
    reason = "Retained legacy render helpers support existing settings integrations"
)]
mod pages_general;
mod pages_idea;
#[allow(
    dead_code,
    reason = "Retained legacy render helpers support existing settings integrations"
)]
mod pages_legacy_terminal;
#[allow(
    dead_code,
    reason = "Retained legacy render helpers support existing settings integrations"
)]
mod pages_services;
mod pages_services_idea;
#[allow(
    dead_code,
    reason = "Legacy settings provenance remains available to integrations"
)]
pub(crate) mod provenance;
pub(crate) mod schema;
#[cfg(test)]
mod tests_idea;
#[cfg(test)]
mod tests_wp_g3;
#[cfg(test)]
mod tests_wp_h3;
#[cfg(test)]
mod tests_wp_p7_3a;
mod widgets;

use kpui::prelude::{BoundAction, IconId, NodeKey, SemanticRole, SlotWriter};
use schema::{CATEGORY_KEYS, SettingsPageId};

use super::super::common::{RenderContext, command_action, icon_button_a11y, key, text_button};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{
    Command,
    settings_h3::{SettingsH3Action, settings_draft as actions},
};

/// Exposes the shared key/value row to the sibling shortcut viewer.
pub(super) fn emit_info_row_pub(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    value: &str,
) {
    widgets::info_row(writer, context, node, label, value);
}

/// Presents one bounded modal with a fixed footer and a tree-and-content body.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.settings_open {
        return;
    }
    let scrim = key("kode/settings/scrim");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    let _ = kpui::kit::Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(route(context, actions::CANCEL));
    let card = key("kode/settings/card");
    writer.begin_container(card, context.styles.shell.settings.dialog);
    writer.on_click(widgets::h3_action(
        context,
        SettingsH3Action::AbsorbCardClick,
    ));
    writer.container(
        card.child(2),
        context.styles.shell.controls.settings_body,
        |writer| {
            sidebar(writer, context, card.child(2).child(1));
            content(writer, context, card.child(2).child(2));
        },
    );
    footer(writer, context, card.child(3));
    writer.end();
    writer.end();
}

/// Resolves selection from the session and falls back to the historical route when necessary.
fn current_page(context: &RenderContext<'_>) -> SettingsPageId {
    context.shell.settings.draft_session.as_ref().map_or_else(
        || SettingsPageId::from_legacy(context.shell.settings_category),
        |session| session.navigation.current(),
    )
}

/// Emits only categories and pages that match either embedded language's search vocabulary.
fn sidebar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let query = &context.shell.settings.search_query;
    let selected = current_page(context);
    writer.container(node, context.styles.shell.settings.sidebar, |writer| {
        search_box(writer, context, node.child(100));
        let mut count = 0;
        for category in 0..CATEGORY_KEYS.len() {
            let pages: Vec<_> = SettingsPageId::ALL
                .into_iter()
                .filter(|page| {
                    page.category() == category
                        && (page.matches(query)
                            || (*page == SettingsPageId::KeymapOverview
                                && pages_idea::keymap_matches(context, query)))
                })
                .collect();
            if pages.is_empty() {
                continue;
            }
            count += pages.len();
            let expanded = !query.trim().is_empty()
                || context
                    .shell
                    .settings
                    .draft_session
                    .as_ref()
                    .is_none_or(|session| session.navigation.expanded[category]);
            let root = node.child(200 + category as u64);
            tree_category(writer, context, root, category, pages[0], expanded);
            if expanded && category != 1 {
                for page in pages {
                    tree_page(
                        writer,
                        context,
                        node.child(300 + page as u64),
                        page,
                        page == selected,
                    );
                }
            }
        }
        if count == 0 {
            writer.text_styled(
                node.child(101),
                context.styles.text.dim,
                &tr("settings-no-match"),
            );
        }
    });
}

/// Category selection and chevron expansion are independent actions with stable identities.
fn tree_category(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    category: usize,
    page: SettingsPageId,
    expanded: bool,
) {
    let label = tr(CATEGORY_KEYS[category]);
    let style = if category == 1 && current_page(context).category() == category {
        context.styles.shell.settings.nav_item_active
    } else {
        context.styles.shell.settings.nav_item
    };
    writer.begin_container(node, style);
    let legacy = [0, 3, 1, 5, 6, 2][category];
    writer.on_click(if SettingsPageId::from_legacy(legacy) == page {
        command_action(context, Command::SettingsCategory(legacy))
    } else {
        route(context, actions::SELECT_PAGE | page as u64)
    });
    writer.a11y(SemanticRole::ListItem, &label);
    if category != 1 {
        let chevron = node.child(1);
        writer.begin_container(chevron, context.styles.shell.settings.header_group);
        writer.on_click(route(context, actions::TOGGLE_CATEGORY | category as u64));
        writer.a11y(
            SemanticRole::Button,
            &tr(if expanded {
                "settings-category-collapse"
            } else {
                "settings-category-expand"
            }),
        );
        writer.text_styled(
            chevron.child(1),
            context.styles.text.muted,
            if expanded { "⌄" } else { "›" },
        );
        writer.end();
    }
    writer.text_styled(node.child(2), context.styles.text.body, &label);
    writer.end();
}

/// A page row carries the shared page identity and a neutral rounded selected state.
fn tree_page(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    page: SettingsPageId,
    selected: bool,
) {
    let style = if selected {
        context.styles.shell.settings.nav_item_active
    } else {
        context.styles.shell.settings.nav_item
    };
    writer.begin_container(node, style);
    writer.on_click(route(context, actions::SELECT_PAGE | page as u64));
    writer.a11y(SemanticRole::ListItem, &tr(page.label_key()));
    writer.text_styled(node.child(1), context.styles.text.dim, "  ");
    writer.text_styled(
        node.child(2),
        context.styles.text.body,
        &tr(page.label_key()),
    );
    writer.end();
}

/// Keeps the search field interactive and its clear control independently clickable.
fn search_box(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let settings = &context.shell.settings;
    let style = if settings.search_focused {
        context.styles.shell.settings.search_box_active
    } else {
        context.styles.shell.settings.search_box
    };
    writer.begin_container(node, style);
    writer.on_click(command_action(context, Command::SettingsFocusSearch));
    writer.a11y(SemanticRole::TextBox, &tr("settings-search-a11y"));
    writer.icon(node.child(1), IconId::Search, context.styles.text.dim);
    let placeholder = tr("settings-search-placeholder");
    let value = if settings.search_query.is_empty() {
        placeholder.as_str()
    } else {
        settings.search_query.as_str()
    };
    writer.text_styled(node.child(2), context.styles.text.body, value);
    if !settings.search_query.is_empty() {
        icon_button_a11y(
            writer,
            node.child(3),
            context.styles.shell.controls.header_icon_button,
            IconId::Close,
            context.styles.text.dim,
            command_action(context, Command::SettingsClearSearch),
            (SemanticRole::Button, &tr("settings-clear-search")),
        );
    }
    writer.end();
}

/// Keeps history and conflict feedback above the independently scrollable form canvas.
fn content(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let page = current_page(context);
    writer.container(node, context.styles.shell.settings.right_pane, |writer| {
        breadcrumb(writer, context, node.child(1), page);
        banners(writer, context, node.child(2));
        writer.container(
            node.child(3),
            context.styles.shell.settings.main_col,
            |writer| {
                pages_idea::emit(writer, context, node.child(3), page);
            },
        );
    });
}

/// Disables unavailable history directions while preserving their visible affordance.
fn breadcrumb(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    page: SettingsPageId,
) {
    let nav = context
        .shell
        .settings
        .draft_session
        .as_ref()
        .map(|session| &session.navigation);
    writer.container(node, context.styles.shell.settings.breadcrumb, |writer| {
        button(
            writer,
            context,
            node.child(1),
            "←",
            ButtonKind::normal(nav.is_some_and(|n| n.cursor > 0)),
            actions::BACK,
        );
        button(
            writer,
            context,
            node.child(2),
            "→",
            ButtonKind::normal(nav.is_some_and(|n| n.cursor + 1 < n.history.len())),
            actions::FORWARD,
        );
        writer.text_styled(
            node.child(3),
            context.styles.text.muted,
            &tr(CATEGORY_KEYS[page.category()]),
        );
        writer.text_styled(node.child(4), context.styles.text.dim, ">");
        writer.text_styled(
            node.child(5),
            context.styles.text.body,
            &tr(page.label_key()),
        );
    });
}

/// Only the disk-conflict state displays overwrite choices; ordinary errors remain separate.
fn banners(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let Some(session) = context.shell.settings.draft_session.as_ref() else {
        return;
    };
    if session.disk_conflict_state.is_some() {
        writer.container(
            node.child(1),
            context.styles.shell.settings.section_card,
            |writer| {
                writer.text_styled(
                    node.child(2),
                    context.styles.text.warn,
                    &tr("settings-disk-conflict"),
                );
                writer.container(
                    node.child(3),
                    context.styles.shell.settings.header_group,
                    |writer| {
                        for (index, (label, action)) in [
                            ("settings-conflict-reload", actions::RELOAD),
                            ("settings-conflict-overwrite", actions::OVERWRITE),
                            ("settings-conflict-keep", actions::KEEP_EDITING),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            button(
                                writer,
                                context,
                                node.child(10 + index as u64),
                                &tr(label),
                                ButtonKind::Normal,
                                action,
                            );
                        }
                    },
                );
            },
        );
    }
    if let Some(error) = &session.error {
        writer.text_styled(
            node.child(4),
            context.styles.text.error,
            &format!("{} {error}", tr("settings-error-prefix")),
        );
    }
}

/// The footer remains outside the scrolling page so Apply never moves off-screen.
fn footer(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let dirty = context
        .shell
        .settings
        .draft_session
        .as_ref()
        .is_some_and(|session| session.is_dirty());
    writer.container(node, context.styles.shell.settings.footer, |writer| {
        text_button(
            writer,
            node.child(1),
            context
                .styles
                .shell
                .controls
                .button_for(&tr("settings-footer-open-json"), false),
            &tr("settings-footer-open-json"),
            context.styles.text.body,
            widgets::h3_action(context, SettingsH3Action::OpenJson),
        );
        writer.container(
            node.child(2),
            context.styles.shell.settings.header_group,
            |writer| {
                button(
                    writer,
                    context,
                    node.child(3),
                    &tr("settings-footer-ok"),
                    ButtonKind::Primary,
                    actions::OK,
                );
                button(
                    writer,
                    context,
                    node.child(4),
                    &tr("settings-footer-cancel"),
                    ButtonKind::Normal,
                    actions::CANCEL,
                );
                button(
                    writer,
                    context,
                    node.child(5),
                    &tr("settings-footer-apply"),
                    ButtonKind::normal(dirty),
                    actions::APPLY,
                );
            },
        );
    });
}

/// Describes button emphasis and interaction as one valid state.
enum ButtonKind {
    Disabled,
    Normal,
    Primary,
}

impl ButtonKind {
    /// Derives a neutral button state from the availability of its action.
    fn normal(enabled: bool) -> Self {
        if enabled {
            Self::Normal
        } else {
            Self::Disabled
        }
    }
}

/// Disabled buttons expose no action and use muted text so an unchanged draft cannot be applied.
fn button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    kind: ButtonKind,
    action: u64,
) {
    let enabled = !matches!(kind, ButtonKind::Disabled);
    let primary = matches!(kind, ButtonKind::Primary);
    writer.begin_container(
        node,
        context
            .styles
            .shell
            .controls
            .button_for(label, primary && enabled),
    );
    if enabled {
        writer.on_click(route(context, action));
    }
    writer.a11y(SemanticRole::Button, label);
    let color = if !enabled {
        context.styles.text.dim
    } else if primary {
        context.styles.text.white
    } else {
        context.styles.text.body
    };
    writer.text_styled(node.child(1), color, label);
    writer.end();
}

/// Shares the existing compact route instead of creating another registry domain.
fn route(context: &RenderContext<'_>, raw: u64) -> BoundAction {
    context.routes.settings_h3.bind(raw)
}
