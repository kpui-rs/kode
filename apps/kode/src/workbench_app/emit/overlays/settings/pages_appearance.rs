// @author kongweiguang
#![deny(unsafe_code)]

//! Restrained IDEA-style Settings -> Appearance page with 2-level Mode + Theme controls.

use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use super::dropdown::{SettingsDropdownId, emit_trigger};
use super::pages_idea::{draft_locale, statusbar_row};
use super::widgets::{self, section_card, segmented_selector, setting_row};
use crate::theme::KodeThemeId;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::theme::UiTheme;
use crate::workbench_app::theme::system_theme::AppearanceMode;

/// Displays 2-level Appearance Mode + Theme selector plus renderer, zoom, font, language, and status bar preferences.
pub(super) fn appearance(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    scroll_row: usize,
) {
    let settings = context.shell.settings.settings_view();
    let skip = scroll_row.min(6);
    let active_dark = settings.theme == UiTheme::Dark;
    let mode = AppearanceMode::from_flags(settings.v5.follow_system_theme, settings.theme);
    let active_preset = KodeThemeId::from_id(&settings.v5.selected_theme_id).unwrap_or(
        if active_dark {
            KodeThemeId::Dark
        } else {
            KodeThemeId::Light
        },
    );
    section_card(
        writer,
        context,
        node.child(10),
        &tr("common-settings-appearance-card"),
        |writer| {
            if skip == 0 {
                mode_row(writer, context, node, mode);
            }
            if skip <= 1 {
                dropdown_row(
                    writer,
                    context,
                    (node.child(23), node.child(24)),
                    ("settings-theme-title", "settings-theme-desc"),
                    SettingsDropdownId::Theme,
                    active_preset.display_name(),
                );
            }
            if skip <= 2 {
                backend_row(writer, context, node, settings.v5.render_backend.as_str());
            }
            if skip <= 3 {
                dropdown_row(
                    writer,
                    context,
                    (node.child(18), node.child(19)),
                    ("settings-ui-zoom-title", "settings-ui-zoom-desc"),
                    SettingsDropdownId::UiZoom,
                    &format!("{}%", settings.v5.ui_scale_pct),
                );
            }
            if skip <= 4 {
                dropdown_row(
                    writer,
                    context,
                    (node.child(20), node.child(21)),
                    ("settings-ui-font-size-title", "settings-ui-font-size-desc"),
                    SettingsDropdownId::UiFontSize,
                    &format!("{} px", settings.v5.ui_font_size),
                );
            }
            if skip <= 5 {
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

fn mode_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    mode: AppearanceMode,
) {
    setting_row(
        writer,
        context,
        node.child(11),
        &tr("settings-appearance-mode-title"),
        &tr("settings-appearance-mode-desc"),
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
    setting_row(writer, context, nodes.0, &title, &tr(labels.1), |writer| {
        emit_trigger(writer, context, nodes.1, id, current, &title);
    });
}

fn h3(context: &RenderContext<'_>, action: SettingsH3Action) -> BoundAction {
    widgets::h3_action(context, action)
}
