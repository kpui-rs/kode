// @author kongweiguang
#![deny(unsafe_code)]

//! Small, aligned Settings pages backed by the same editable snapshot.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::dropdown::{SettingsDropdownId, emit_trigger};
use super::schema::SettingsPageId;
use super::widgets::{
    self, SwitchState, pill_switch, section_card, segmented_selector, setting_row,
};
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::messages::settings_h3::settings_draft as draft_actions;

/// Keeps page routing exhaustive so navigation and the form canvas cannot diverge.
pub(super) fn emit_with_scroll(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    page: SettingsPageId,
    scroll_row: usize,
) {
    match page {
        SettingsPageId::AppearanceGeneral => appearance(writer, context, node, scroll_row),
        SettingsPageId::KeymapOverview => keymap(writer, context, node, scroll_row),
        SettingsPageId::EditorGeneral => super::pages_editor::editor_general(writer, context, node),
        SettingsPageId::EditorFontTabs => super::pages_editor::editor_font(writer, context, node),
        SettingsPageId::VersionControlGit => super::pages_services_idea::git(writer, context, node),
        SettingsPageId::LanguagesLsp => super::pages_services_idea::lsp(writer, context, node),
        SettingsPageId::ToolsTerminal => {
            super::pages_services_idea::terminal(writer, context, node);
        }
        SettingsPageId::ToolsPluginsAbout => {
            super::pages_services_idea::plugins_about(writer, context, node);
        }
    }
}

/// Displays live theme swatches and deferred renderer, language, and status bar preferences.
fn appearance(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    scroll_row: usize,
) {
    let settings = context.shell.settings.settings_view();
    let skip = scroll_row.min(5);
    section_card(
        writer,
        context,
        node.child(10),
        &tr("common-settings-appearance-card"),
        |writer| {
            if skip == 0 {
                widgets::theme_thumbnail_grid_8(writer, context, node.child(11));
            }
            if skip <= 1 {
                setting_row(
                    writer,
                    context,
                    node.child(12),
                    &tr("common-settings-backend-title"),
                    &tr("common-settings-backend-desc"),
                    |writer| {
                        let auto = tr("common-settings-backend-auto");
                        let options = [
                            (
                                auto.as_str(),
                                settings.v5.render_backend == "auto",
                                h3(context, SettingsH3Action::SetRenderBackend(0)),
                            ),
                            (
                                "GPU",
                                settings.v5.render_backend == "gpu",
                                h3(context, SettingsH3Action::SetRenderBackend(1)),
                            ),
                            (
                                "CPU",
                                settings.v5.render_backend == "cpu",
                                h3(context, SettingsH3Action::SetRenderBackend(2)),
                            ),
                        ];
                        segmented_selector(writer, context, node.child(13), &options);
                    },
                );
            }
            if skip <= 2 {
                dropdown_row(
                    writer,
                    context,
                    (node.child(18), node.child(19)),
                    ("settings-ui-zoom-title", "settings-ui-zoom-desc"),
                    SettingsDropdownId::UiZoom,
                    &format!("{}%", settings.v5.ui_scale_pct),
                );
            }
            if skip <= 3 {
                dropdown_row(
                    writer,
                    context,
                    (node.child(20), node.child(21)),
                    ("settings-ui-font-size-title", "settings-ui-font-size-desc"),
                    SettingsDropdownId::UiFontSize,
                    &format!("{} px", settings.v5.ui_font_size),
                );
            }
            if skip <= 4 {
                let locale = draft_locale(settings);
                let lang_label = tr(if locale == "zh-CN" {
                    "settings-ui-language-chinese"
                } else {
                    "settings-ui-language-english"
                });
                dropdown_row(
                    writer,
                    context,
                    (node.child(14), node.child(15)),
                    ("settings-ui-language-title", "settings-ui-language-desc"),
                    SettingsDropdownId::UiLanguage,
                    &lang_label,
                );
            }
            statusbar_row(writer, context, node, settings);
        },
    );
}

fn dropdown_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    nodes: (NodeKey, NodeKey),
    labels: (&str, &str),
    id: SettingsDropdownId,
    current: &str,
) {
    let title = tr(labels.0);
    setting_row(writer, context, nodes.0, &title, &tr(labels.1), |writer| {
        emit_trigger(writer, context, nodes.1, id, current, &title);
    });
}

/// Exposes only the optional status items that the existing status bar can actually hide.
fn statusbar_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    settings: &crate::workbench_app::shell_state::SettingsState,
) {
    setting_row(
        writer,
        context,
        node.child(16),
        &tr("settings-statusbar-title"),
        &tr("settings-statusbar-desc"),
        |writer| {
            let action = context.routes.settings_h3.bind(
                crate::workbench_app::messages::settings_h3::settings_draft::TOGGLE_STATUSBAR,
            );
            pill_switch(
                writer,
                context,
                node.child(17),
                SwitchState::for_flag(settings.statusbar_visibility.hidden_bits() == 0),
                action,
            );
        },
    );
}

/// Resolves the pending locale separately from the process-wide applied locale.
pub(super) fn draft_locale(settings: &crate::workbench_app::shell_state::SettingsState) -> String {
    kode_core::workbench::JsoncParser
        .parse(&settings.jsonc_source)
        .ok()
        .and_then(|root| {
            root.get("workbench.locale")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| match crate::workbench_app::i18n::app_locale() {
            kode_core::i18n::LocaleId::ZhCn => "zh-CN".to_owned(),
            _ => "en-US".to_owned(),
        })
}

const KEYMAP_ROWS: [(&str, &str); 7] = [
    ("common-settings-sc-everywhere", "search.everywhere"),
    ("common-settings-sc-actions", "quickopen.actions"),
    ("common-settings-sc-files", "quickopen.files"),
    ("common-settings-sc-settings", "view.settings"),
    ("common-settings-sc-close-tab", "file.close_tab"),
    ("common-settings-sc-docks", "view.toggle_left_dock"),
    ("cmd-git-log", "git.log"),
];

/// Returns the total visible shortcut rows (core recordable + remaining preset bindings).
pub(super) fn visible_keymap_row_count(context: &RenderContext<'_>) -> usize {
    let query = active_keymap_query(context);
    let matches_core = keymap_matches(context, &query);
    let show_all_when_page_matches = !matches_core && SettingsPageId::KeymapOverview.matches(&query);
    let keymap = draft_keymap(context);
    let core_count = KEYMAP_ROWS
        .iter()
        .filter(|(label_key, command)| {
            let label = tr(label_key);
            let chord = effective_chord(context, command);
            query.is_empty()
                || shortcut_matches(&label, &chord, command, &query)
                || show_all_when_page_matches
        })
        .count();
    let extra_count = super::super::keymap_settings::extra_preset_bindings(
        keymap.preset,
        &keymap.overrides,
        &query,
        show_all_when_page_matches,
    )
    .len();
    core_count + extra_count
}

fn active_keymap_query(context: &RenderContext<'_>) -> String {
    if context.shell.settings.font_size_editing {
        String::new()
    } else {
        context.shell.settings.search_query.trim().to_lowercase()
    }
}

/// Shows editable core shortcuts, live filter box, conflicts, and all preset bindings.
fn keymap(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey, scroll_row: usize) {
    use super::super::keymap_settings::{
        KeymapSettingsRoutes, conflicts_for_preset, emit_conflict_summary, emit_preset_summary,
    };
    let query = active_keymap_query(context);
    let show_all = !keymap_matches(context, &query) && SettingsPageId::KeymapOverview.matches(&query);
    let km = draft_keymap(context);
    emit_preset_summary(
        writer,
        context,
        node.child(9),
        km.preset,
        km.overrides.len(),
        KeymapSettingsRoutes {
            select_preset: Some(context.routes.w10.select_keymap_preset),
            import_jetbrains: None,
            import_vscode: None,
            reset_overrides: Some(context.routes.w10.reset_keymap_overrides.bind(0)),
        },
    );
    emit_keymap_filter_bar(writer, context, node.child(7));
    let conflicts = conflicts_for_preset(km.preset, &km.overrides);
    emit_conflict_summary(
        writer,
        context,
        node.child(8),
        &conflicts,
        (!conflicts.is_empty()).then(|| context.routes.w10.reset_keymap_overrides.bind(0)),
    );
    emit_keymap_rows(writer, context, node, &km, (&query, show_all, scroll_row));
}

fn emit_keymap_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    km: &crate::workbench_app::picker::key_recorder::UserKeymapFile,
    filter: (&str, bool, usize),
) {
    use super::super::keymap_settings::{
        emit_recordable_shortcut_row, emit_recordable_shortcut_row_with_when, extra_preset_bindings,
    };
    let (query, show_all, skip) = filter;
    let extras = extra_preset_bindings(km.preset, &km.overrides, query, show_all);
    let mut visible_idx = 0_usize;
    section_card(writer, context, node.child(10), &tr("common-settings-sc-card"), |writer| {
        for (index, (label_key, command)) in KEYMAP_ROWS.into_iter().enumerate() {
            let label = tr(label_key);
            let chord = effective_chord(context, command);
            if query.is_empty() || shortcut_matches(&label, &chord, command, query) || show_all {
                if visible_idx >= skip {
                    let overridden = km.overrides.iter().any(|b| b.action_id == command);
                    let clear = overridden.then(|| {
                        context.routes.settings_h3.bind(draft_actions::CLEAR_KEYMAP_BINDING | index as u64)
                    });
                    emit_recordable_shortcut_row(
                        writer, context, node.child(20 + index as u64), &label, &chord, command,
                        context.routes.w10.open_key_recorder.bind(index as u64), clear,
                    );
                }
                visible_idx += 1;
            }
        }
        for row in extras {
            if visible_idx >= skip {
                let rec_idx = KEYMAP_ROWS.len() + row.stable_idx;
                let overridden = km.overrides.iter().any(|b| b.action_id == row.action_id);
                let clear = overridden.then(|| {
                    context.routes.settings_h3.bind(draft_actions::CLEAR_KEYMAP_BINDING | rec_idx as u64)
                });
                emit_recordable_shortcut_row_with_when(
                    writer, context, node.child(40 + row.stable_idx as u64),
                    &row.label, &row.chord, &row.action_id, row.when_hint.as_deref(),
                    context.routes.w10.open_key_recorder.bind(rec_idx as u64), clear,
                );
            }
            visible_idx += 1;
        }
    });
}

/// Emits the inline Keymap search/filter input reusing the live Settings search field state.
fn emit_keymap_filter_bar(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    use crate::icons::KodeIcon;
    use crate::workbench_app::emit::common::{command_action, icon_button_a11y};
    use crate::workbench_app::messages::Command;
    use kpui::prelude::SemanticRole;
    let settings = &context.shell.settings;
    let style = if settings.search_focused {
        context.styles.shell.settings.search_box_active
    } else {
        context.styles.shell.settings.search_box
    };
    writer.begin_container(node, style);
    writer.on_click(command_action(context, Command::SettingsFocusSearch));
    writer.a11y(SemanticRole::TextBox, &tr("settings-search-a11y"));
    writer.icon_source(
        node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.dim,
    );
    let placeholder = tr("settings-keymap-filter-placeholder");
    let visible = if settings.font_size_editing {
        ""
    } else {
        settings.search_query.as_str()
    };
    let text_style = if visible.is_empty() {
        context.styles.text.dim
    } else {
        context.styles.text.body
    };
    writer.text_styled(
        node.child(2),
        text_style,
        if visible.is_empty() {
            placeholder.as_str()
        } else {
            visible
        },
    );
    if !visible.is_empty() {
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

/// Keeps tree filtering in sync with live keymap overrides, preset chords, and full preset list.
pub(super) fn keymap_matches(context: &RenderContext<'_>, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return false;
    }
    if KEYMAP_ROWS.iter().any(|(label, command)| {
        shortcut_matches(
            &tr(label),
            &effective_chord(context, command),
            command,
            &query,
        )
    }) {
        return true;
    }
    let keymap = draft_keymap(context);
    !super::super::keymap_settings::extra_preset_bindings(
        keymap.preset,
        &keymap.overrides,
        &query,
        false,
    )
    .is_empty()
}

/// Resolves the draft keymap so previews and conflicts match the editable controls.
fn draft_keymap(
    context: &RenderContext<'_>,
) -> crate::workbench_app::picker::key_recorder::UserKeymapFile {
    context.shell.settings.draft_session.as_ref().map_or_else(
        || crate::workbench_app::picker::key_recorder::UserKeymapFile {
            preset: context.shell.w6.keymap_preset,
            overrides: context.shell.w6.keymap_overrides.clone(),
        },
        |session| session.keymap_draft.clone(),
    )
}

/// Resolves a user override before falling back to the selected preset.
fn effective_chord(context: &RenderContext<'_>, command: &str) -> String {
    let keymap = draft_keymap(context);
    draft_actions::keymap::keymap_resolver::effective_chord_label(
        keymap.preset,
        &keymap.overrides,
        command,
    )
}

/// Matches the displayed shortcut label, effective chord, or stable command ID.
fn shortcut_matches(label: &str, chord: &str, command: &str, query: &str) -> bool {
    label.to_lowercase().contains(query)
        || chord.to_lowercase().contains(query)
        || command.contains(query)
}

/// Shares one row layout across all boolean controls.
pub(super) fn toggle(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    labels: (&str, &str),
    value: bool,
    action: BoundAction,
) {
    setting_row(
        writer,
        context,
        node,
        &tr(labels.0),
        &tr(labels.1),
        |writer| {
            pill_switch(
                writer,
                context,
                node.child(10),
                SwitchState::for_flag(value),
                action,
            );
        },
    );
}

/// Binds an existing typed setting action to the common route.
fn h3(context: &RenderContext<'_>, action: SettingsH3Action) -> BoundAction {
    widgets::h3_action(context, action)
}
