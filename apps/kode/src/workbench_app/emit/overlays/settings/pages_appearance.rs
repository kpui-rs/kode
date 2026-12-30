// @author kongweiguang
#![deny(unsafe_code)]

//! Restrained Settings -> Appearance page with 2-level Mode + Theme controls.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::dropdown::{SettingsDropdownId, emit_trigger};
use super::pages_workbench::{draft_locale, statusbar_row};
use super::widgets::{self, form_row, section_card, segmented_selector};
use crate::theme::KodeThemeFamily;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::theme::system_theme::AppearanceMode;

const APPEARANCE_ROWS: [(&str, &str, &str); 7] = [
    ("settings-appearance-mode-title", "settings-appearance-mode-desc", "workbench.followSystemTheme"),
    ("settings-theme-title", "settings-theme-desc", "workbench.colorTheme"),
    ("common-settings-backend-title", "common-settings-backend-desc", "render.backend"),
    ("settings-ui-zoom-title", "settings-ui-zoom-desc", "workbench.uiScale"),
    ("settings-ui-font-size-title", "settings-ui-font-size-desc", "workbench.uiFontSize"),
    ("settings-ui-language-title", "settings-ui-language-desc", "workbench.locale"),
    ("settings-statusbar-title", "settings-statusbar-desc", "workbench.statusBar.hidden"),
];

/// Displays orthogonal Appearance Mode (`System | Light | Dark`) + 6-family Color Theme selector
/// plus renderer, zoom, font, language, and status bar preferences.
pub(super) fn appearance(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    scroll_row: usize,
) {
    let settings = context.shell.settings.settings_view();
    let filter = widgets::should_filter_page_rows(context, &APPEARANCE_ROWS);
    let show = |idx: usize| {
        let (t, d, k) = APPEARANCE_ROWS[idx];
        widgets::row_visible(context, filter, t, d, k)
    };
    let skip = if filter { 0 } else { scroll_row.min(6) };
    let mode = AppearanceMode::from_flags(settings.v5.follow_system_theme, settings.theme);
    let active_family =
        KodeThemeFamily::from_id(&settings.v5.selected_theme_id).unwrap_or_default();
    let active_theme_label = context
        .plugin_snapshot
        .and_then(|snap| snap.find_plugin_theme(&settings.v5.selected_theme_id))
        .map(|entry| entry.name.as_str())
        .unwrap_or_else(|| active_family.display_name());
    section_card(
        writer,
        context,
        node.child(10),
        &tr("common-settings-appearance-card"),
        |writer| {
            if skip == 0 && show(0) {
                mode_row(writer, context, node, mode);
            }
            if skip <= 1 && show(1) {
                dropdown_row(
                    writer,
                    context,
                    (node.child(23), node.child(24)),
                    ("settings-theme-title", "settings-theme-desc"),
                    SettingsDropdownId::Theme,
                    active_theme_label,
                );
            }
            if skip <= 2 && show(2) {
                backend_row(writer, context, node, settings.v5.render_backend.as_str());
            }
            if skip <= 3 && show(3) {
                dropdown_row(
                    writer,
                    context,
                    (node.child(18), node.child(19)),
                    ("settings-ui-zoom-title", "settings-ui-zoom-desc"),
                    SettingsDropdownId::UiZoom,
                    &format!("{}%", settings.v5.ui_scale_pct),
                );
            }
            if skip <= 4 && show(4) {
                dropdown_row(
                    writer,
                    context,
                    (node.child(20), node.child(21)),
                    ("settings-ui-font-size-title", "settings-ui-font-size-desc"),
                    SettingsDropdownId::UiFontSize,
                    &format!("{} px", settings.v5.ui_font_size),
                );
            }
            if skip <= 5 && show(5) {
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
            if show(6) {
                statusbar_row(writer, context, node, settings);
            }
        },
    );
}

fn mode_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    mode: AppearanceMode,
) {
    form_row(
        writer,
        context,
        node.child(11),
        &tr("settings-appearance-mode-title"),
        Some(&tr("settings-appearance-mode-desc")),
        |writer| {
            let sys_lbl = tr("settings-appearance-mode-system");
            let light_lbl = tr("settings-appearance-mode-light");
            let dark_lbl = tr("settings-appearance-mode-dark");
            let options = [
                (
                    sys_lbl.as_str(),
                    mode == AppearanceMode::System,
                    h3(context, SettingsH3Action::SetAppearanceMode(0)),
                ),
                (
                    light_lbl.as_str(),
                    mode == AppearanceMode::Light,
                    h3(context, SettingsH3Action::SetAppearanceMode(1)),
                ),
                (
                    dark_lbl.as_str(),
                    mode == AppearanceMode::Dark,
                    h3(context, SettingsH3Action::SetAppearanceMode(2)),
                ),
            ];
            segmented_selector(writer, context, node.child(22), &options);
        },
    );
}

fn backend_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    backend: &str,
) {
    form_row(
        writer,
        context,
        node.child(12),
        &tr("common-settings-backend-title"),
        Some(&tr("common-settings-backend-desc")),
        |writer| {
            let auto = tr("common-settings-backend-auto");
            let options = [
                (
                    auto.as_str(),
                    backend == "auto",
                    h3(context, SettingsH3Action::SetRenderBackend(0)),
                ),
                (
                    "GPU",
                    backend == "gpu",
                    h3(context, SettingsH3Action::SetRenderBackend(1)),
                ),
                (
                    "CPU",
                    backend == "cpu",
                    h3(context, SettingsH3Action::SetRenderBackend(2)),
                ),
            ];
            segmented_selector(writer, context, node.child(13), &options);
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
    form_row(writer, context, nodes.0, &title, Some(&tr(labels.1)), |writer| {
        emit_trigger(writer, context, nodes.1, id, current, &title);
    });
}

fn h3(context: &RenderContext<'_>, action: SettingsH3Action) -> BoundAction {
    widgets::h3_action(context, action)
}
