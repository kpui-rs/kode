// @author kongweiguang
#![deny(unsafe_code)]

//! Settings tree, history header, scrollable pages, and fixed action footer.

pub(crate) mod catalog_display;
mod chrome;
pub(crate) mod dropdown;
mod font_family;
pub(crate) mod keymap_labels;
pub(crate) mod keymap_recorder_modal;
pub(crate) mod keymap_reserved;
mod numeric_field;
mod pages_appearance;
mod pages_editor;
pub(crate) mod pages_formatting;
mod pages_workbench;
pub(crate) mod pages_lsp;
pub(crate) mod pages_plugins;
mod pages_services;
pub(crate) mod provenance;
#[cfg(test)]
mod redesign_tests;
pub(crate) mod schema;
pub(crate) mod scroll;
#[cfg(test)]
mod settings_keymap_and_layout_tests;
#[cfg(test)]
mod tests_workbench;
#[cfg(test)]
mod sidebar_and_zoom_tests;
#[cfg(test)]
mod settings_controls_and_hooks_tests;
#[cfg(test)]
mod tests_plugins;
#[cfg(test)]
mod settings_contrast_tests;
#[cfg(test)]
mod settings_parity_tests;
#[cfg(test)]
mod categories_and_git_tests;
#[cfg(test)]
mod themes_and_controls_tests;
#[cfg(test)]
mod palette_and_provenance_tests;
mod widgets;

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};
use schema::{CATEGORY_KEYS, SettingsPageId};

use super::super::common::{RenderContext, command_action, icon_button_a11y, key};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::{
    Command,
    settings_h3::{SettingsH3Action, settings_draft as actions},
};

/// Presents one bounded modal with a fixed footer and a tree-and-content body.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.settings_open {
        return;
    }
    let scrim = key("kode/settings/scrim");
    // Reuse the legacy scrim slot so no settings style ID becomes unread.
    let _ = context.styles.shell.controls.settings_body;
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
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
    writer.a11y(SemanticRole::Region, &tr("settings-title"));
    writer.on_click(widgets::h3_action(
        context,
        SettingsH3Action::AbsorbCardClick,
    ));
    chrome::titlebar(writer, context, card.child(1));
    writer.container(
        card.child(2),
        context.styles.shell.settings.body,
        |writer| {
            sidebar(writer, context, card.child(2).child(1));
            writer.container(
                card.child(2).child(4),
                context.styles.shell.settings.pane_divider,
                |_| {},
            );
            content(writer, context, card.child(2).child(2));
        },
    );
    chrome::footer(writer, context, card.child(3));
    writer.end();
    writer.end();
    // Emit active popovers as siblings of `scrim` so its 12px padding cannot shift bounds.
    let page = current_page(context);
    dropdown::emit_active_popup(writer, context, page);
    if page == SettingsPageId::Plugins {
        pages_plugins::popover::emit_gear_popover(writer, context);
    }
}

/// Resolves selection from the session and falls back to the historical route when necessary.
fn current_page(context: &RenderContext<'_>) -> SettingsPageId {
    context.shell.settings.draft_session.as_ref().map_or_else(
        || SettingsPageId::from_legacy(context.shell.settings_category),
        |session| session.navigation.current(),
    )
}

/// Collects visible sidebar category groups and total row count for scrolling.
fn collect_sidebar_rows(
    context: &RenderContext<'_>,
    query: &str,
    selected: SettingsPageId,
) -> (usize, Vec<(usize, Vec<SettingsPageId>, bool)>) {
    let mut visible_rows = 0_usize;
    let mut category_rows = Vec::new();
    for category in 0..CATEGORY_KEYS.len() {
        let pages: Vec<_> = SettingsPageId::ALL
            .into_iter()
            .filter(|page| {
                page.category() == category
                    && (page.matches(query)
                        || (*page == SettingsPageId::KeymapOverview
                            && pages_workbench::keymap_matches(context, query))
                        || (*page == SettingsPageId::Plugins
                            && selected == SettingsPageId::Plugins))
            })
            .collect();
        if pages.is_empty() {
            continue;
        }
        let expanded = !query.trim().is_empty()
            || context
                .shell
                .settings
                .draft_session
                .as_ref()
                .is_none_or(|session| session.navigation.expanded[category]);
        visible_rows += 1;
        if pages.len() > 1 && expanded {
            visible_rows += pages.len();
        }
        category_rows.push((category, pages, expanded));
    }
    (visible_rows, category_rows)
}

/// Emits only categories and pages that match either embedded language's search vocabulary.
fn sidebar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let query = if context.shell.settings.font_size_editing {
        ""
    } else {
        context.shell.settings.search_query.as_str()
    };
    let selected = current_page(context);
    let (visible_rows, category_rows) = collect_sidebar_rows(context, query, selected);
    writer.begin_container(node, context.styles.shell.settings.sidebar);
    apply_sidebar_width_override(writer, context.viewport.width.0);
    writer.container(
        node.child(99),
        context.styles.shell.settings.form.search_wrap,
        |writer| {
            search_box(writer, context, node.child(100));
        },
    );
    scroll::emit_sidebar_tree(writer, context, node, visible_rows, |writer, skip_rows| {
        if category_rows.is_empty() {
            writer.text_styled(
                node.child(101),
                context.styles.text.dim,
                &tr("settings-no-match"),
            );
            return;
        }
        let mut row_idx = 0_usize;
        for (category, pages, expanded) in &category_rows {
            let root = node.child(200 + *category as u64);
            let display = if pages.len() == 1 {
                CategoryDisplay::Leaf
            } else {
                CategoryDisplay::Branch {
                    expanded: *expanded,
                }
            };
            if row_idx >= skip_rows {
                tree_category(writer, context, root, *category, pages[0], display);
            }
            row_idx += 1;
            if matches!(display, CategoryDisplay::Branch { expanded: true }) {
                for &page in pages {
                    if row_idx >= skip_rows {
                        tree_page(
                            writer,
                            context,
                            node.child(300 + page as u64),
                            page,
                            page == selected,
                        );
                    }
                    row_idx += 1;
                }
            }
        }
    });
    writer.end();
}

/// Clamps the Settings sidebar width proportionally on narrow zoomed viewports.
fn apply_sidebar_width_override(writer: &mut SlotWriter, viewport_w: f32) {
    let dialog_w = (viewport_w - scroll::SCRIM_PAD * 2.0).clamp(0.0, scroll::DIALOG_MAX_W);
    let sidebar_w = (dialog_w * 0.28).clamp(148.0, scroll::SIDEBAR_W);
    if sidebar_w < scroll::SIDEBAR_W - 0.5
        && let Ok(ov) = kpui::types::LayoutOverride::new_checked(
            sidebar_w,
            0.0,
            0.0,
            0.0,
            kpui::types::LayoutOverrideFlags::FIXED_W,
        )
    {
        writer.set_layout_override(ov);
    }
}

/// Distinguishes single-page leaf categories from expandable multi-page branches.
#[derive(Clone, Copy)]
enum CategoryDisplay {
    Leaf,
    Branch { expanded: bool },
}

/// Category selection and chevron expansion are independent actions with stable identities.
fn tree_category(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    category: usize,
    page: SettingsPageId,
    display: CategoryDisplay,
) {
    let is_leaf = matches!(display, CategoryDisplay::Leaf);
    let expanded = matches!(display, CategoryDisplay::Branch { expanded: true });
    let label = tr(CATEGORY_KEYS[category]);
    let active = is_leaf && current_page(context) == page;
    let style = if active {
        context.styles.shell.settings.nav_item_active
    } else {
        context.styles.shell.settings.nav_item
    };
    let text_style = if active {
        context.styles.shell.settings.form.nav_cat_text_active
    } else {
        context.styles.shell.settings.form.nav_cat_text
    };
    writer.begin_container(node, style);
    let legacy = [0, 3, 1, 8, 5, 6, 2, 7][category];
    writer.on_click(if SettingsPageId::from_legacy(legacy) == page {
        command_action(context, Command::SettingsCategory(legacy))
    } else {
        route(context, actions::SELECT_PAGE | page as u64)
    });
    writer.a11y(SemanticRole::ListItem, &label);
    let chevron = node.child(1);
    if is_leaf {
        writer.begin_container(chevron, context.styles.shell.settings.dropdown.chevron_spacer);
        writer.end();
    } else {
        writer.begin_container(chevron, context.styles.shell.settings.dropdown.chevron_slot);
        writer.on_click(route(context, actions::TOGGLE_CATEGORY | category as u64));
        writer.a11y(
            SemanticRole::Button,
            &tr(if expanded {
                "settings-category-collapse"
            } else {
                "settings-category-expand"
            }),
        );
        writer.icon_source(
            chevron.child(1),
            if expanded {
                KodeIcon::ChevronDown.source()
            } else {
                KodeIcon::ChevronRight.source()
            },
            context.styles.text.muted,
        );
        writer.end();
    }
    writer.text_styled(node.child(2), text_style, &label);
    writer.end();
}

/// A page row carries the shared page identity and a full-bleed solid accent selected state.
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
    let text_style = if selected {
        context.styles.shell.settings.form.nav_page_text_active
    } else {
        context.styles.shell.settings.form.nav_page_text
    };
    writer.begin_container(node, style);
    writer.on_click(route(context, actions::SELECT_PAGE | page as u64));
    writer.a11y(SemanticRole::ListItem, &tr(page.label_key()));
    writer.begin_container(
        node.child(1),
        context.styles.shell.settings.dropdown.child_indent,
    );
    writer.end();
    writer.text_styled(node.child(2), text_style, &tr(page.label_key()));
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
    if settings.font_size_editing {
        writer.on_click(route(context, actions::FOCUS_SEARCH));
    } else {
        writer.on_click(command_action(context, Command::SettingsFocusSearch));
    }
    writer.a11y(SemanticRole::TextBox, &tr("settings-search-a11y"));
    writer.icon_source(node.child(1), KodeIcon::Search.source(), context.styles.text.dim);
    let placeholder = tr("settings-search-placeholder");
    let placeholder = placeholder
        .strip_suffix("...")
        .map_or_else(|| placeholder.clone(), |prefix| format!("{prefix}…"));
    let visible_query = if settings.font_size_editing {
        ""
    } else {
        settings.search_query.as_str()
    };
    let value = if visible_query.is_empty() {
        placeholder.as_str()
    } else {
        visible_query
    };
    let text_style = if visible_query.is_empty() {
        context.styles.text.dim
    } else if settings.search_select_all {
        context.styles.text.accent
    } else {
        context.styles.text.body
    };
    writer.text_styled(node.child(2), text_style, value);
    if !settings.font_size_editing && !settings.search_query.is_empty() {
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
    writer.end();
}

/// Keeps history and conflict feedback above the independently scrollable form canvas.
fn content(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let page = current_page(context);
    writer.container(node, context.styles.shell.settings.right_pane, |writer| {
        if page == SettingsPageId::Plugins {
            pages_plugins::emit_header(writer, context, node.child(1));
        } else {
            chrome::breadcrumb(writer, context, node.child(1), page);
        }
        banners(writer, context, node.child(2));
        writer.container(
            node.child(3),
            context.styles.shell.settings.main_col,
            |writer| {
                if page == SettingsPageId::Plugins {
                    pages_plugins::emit_live(writer, context, node.child(3));
                } else {
                    scroll::emit_body(writer, context, node.child(3), page);
                }
            },
        );
    });
}

/// Only the disk-conflict state displays overwrite choices; ordinary errors remain separate.
fn banners(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    provenance::emit_jsonc_validation_banner(writer, context, node.child(9));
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
                            chrome::action_button(
                                writer,
                                context,
                                node.child(10 + index as u64),
                                &tr(label),
                                chrome::ButtonKind::Normal,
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

/// Shares the existing compact route instead of creating another registry domain.
pub(super) fn route(context: &RenderContext<'_>, raw: u64) -> BoundAction {
    context.routes.settings_h3.bind(raw)
}
