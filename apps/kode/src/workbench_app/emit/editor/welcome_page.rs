// @author kongweiguang
#![deny(unsafe_code)]

//! Dedicated Fluent-localized Welcome view replacing the legacy fake Rust snippet buffer.
//!
//! All labels come from `welcome.ftl`, all colors/spacing reuse registered `ChromeStyles`
//! design tokens (`0` hardcoded tokens), and all shortcuts query `effective_shortcut_for_command`.

use kode_core::i18n::LocaleId;
use kpui::prelude::{BoundAction, NodeKey, SemanticRole, SlotWriter};

use super::super::common::{RenderContext, command_action, key};
use crate::icons::KodeIcon;
use crate::keymap::effective_shortcut_for_command;
use crate::theme::KodeThemeId;
use crate::workbench_app::i18n::{app_locale, tr};
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;

const MAX_RECENT_SHOWN: usize = 6;
const MAX_PATH_CHARS: usize = 40;

/// Reports whether the active center tab is Kode's dedicated non-text Welcome page.
pub(crate) fn is_active(context: &RenderContext<'_>) -> bool {
    context
        .view
        .tabs
        .iter()
        .find(|tab| tab.active)
        .is_some_and(|tab| tab.path == "Welcome")
}

/// Emits a balanced 2×2 Welcome layout fitting Start, Recent, Quick Setup, and Shortcuts above the fold.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let root = key("kode/welcome");
    let pane_label = tr("welcome-pane-a11y");
    let styles = &context.styles.shell.settings;

    writer.begin_container(root, context.styles.shell.editor.surface);
    writer.a11y(SemanticRole::Pane, &pane_label);
    writer.container(root.child(1), styles.main_col, |writer| {
        emit_brand_header(writer, context, root.child(10));
        writer.container(root.child(15), styles.grid_row, |writer| {
            emit_start_section(writer, context, root.child(20));
            emit_recent_section(writer, context, root.child(30));
        });
        writer.container(root.child(35), styles.grid_row, |writer| {
            emit_quick_setup_section(writer, context, root.child(40));
            emit_shortcuts_section(writer, context, root.child(50));
        });
    });
    writer.end();
}

/// Emits the brand badge, localized title, and concise tagline.
fn emit_brand_header(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let title = tr("welcome-brand-title");
    let subtitle = tr("welcome-brand-subtitle");
    let styles = &context.styles.shell.settings;

    writer.container(node, styles.setting_row, |writer| {
        writer.container(node.child(1), styles.header_group, |writer| {
            writer.container(node.child(2), context.styles.shell.controls.badge, |w| {
                w.text_static(node.child(3), context.styles.text.white, "KO");
            });
            writer.container(node.child(4), styles.setting_text_col, |w| {
                w.text_styled(node.child(5), context.styles.text.title, &title);
                w.text_styled(node.child(6), context.styles.text.muted, &subtitle);
            });
        });
    });
}

/// Emits the primary Start actions wired directly to real workbench commands.
fn emit_start_section(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let heading = tr("welcome-section-start");
    let styles = &context.styles.shell.settings;
    let items: [(KodeIcon, &str, Command); 6] = [
        (KodeIcon::NewFile, "welcome-action-new-file", Command::NewFile),
        (KodeIcon::FolderOpen, "welcome-action-open-folder", Command::OpenFolderDialog),
        (KodeIcon::File, "welcome-action-open-file", Command::OpenQuickOpenFiles),
        (KodeIcon::GitBranch, "welcome-action-clone-repo", Command::OpenQuickOpenCommands),
        (KodeIcon::Search, "welcome-action-command-palette", Command::OpenQuickOpenCommands),
        (KodeIcon::Settings, "welcome-action-settings", Command::ToggleSettings),
    ];

    writer.container(node, styles.section_card, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &heading);
        for (idx, (icon, label_key, cmd)) in items.into_iter().enumerate() {
            let label = tr(label_key);
            let row = node.child(10 + idx as u64);
            emit_action_row(writer, context, row, icon, &label, command_action(context, cmd));
        }
    });
}

/// Emits up to `MAX_RECENT_SHOWN` recent workspaces with cleaned display paths plus overflow trigger.
fn emit_recent_section(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let heading = tr("welcome-section-recent");
    let styles = &context.styles.shell.settings;

    writer.container(node, styles.section_card, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &heading);
        if context.recent_workspaces.is_empty() {
            let empty = tr("welcome-recent-empty");
            writer.text_styled(node.child(2), context.styles.text.dim, &empty);
            return;
        }
        for (idx, entry) in context
            .recent_workspaces
            .iter()
            .take(MAX_RECENT_SHOWN)
            .enumerate()
        {
            let row = node.child(10 + idx as u64);
            let path_id = context.intern(&entry.path);
            let action = context.routes.open_recent_project.bind(path_id);
            let pin_action = context.routes.welcome_action.bind(
                crate::workbench_app::startup_view::WelcomeRouteAction::TogglePinRecent(path_id).encode(),
            );
            let remove_action = context.routes.welcome_action.bind(
                crate::workbench_app::startup_view::WelcomeRouteAction::RemoveRecent(path_id).encode(),
            );
            let short_path = format_recent_path(&entry.path);
            let pin_label = tr(if entry.pinned { "common-recent-unpin" } else { "common-recent-pin" });
            let remove_label = tr("common-recent-remove");
            let pin_fg = if entry.pinned { context.styles.text.accent } else { context.styles.text.dim };
            writer.container(row, styles.setting_row, |writer| {
                writer.begin_container(row.child(1), context.styles.shell.controls.menu_item);
                writer.on_click(action);
                writer.a11y(SemanticRole::Button, &entry.display_name);
                writer.icon_source(row.child(2), KodeIcon::Folder.source(), context.styles.text.muted);
                writer.text_styled(row.child(3), context.styles.text.body, &entry.display_name);
                writer.text_styled(row.child(4), context.styles.text.dim, &short_path);
                writer.end();
                // Fixed-width pin and reserved remove slots prevent horizontal shifting on hover.
                writer.container(row.child(5), styles.header_group, |writer| {
                    super::super::common::icon_button_a11y(
                        writer,
                        row.child(6),
                        context.styles.shell.editor.tab_close,
                        kpui::prelude::IconId::Tag,
                        pin_fg,
                        pin_action,
                        (SemanticRole::ToggleButton, &pin_label),
                    );
                    super::super::common::icon_button_a11y(
                        writer,
                        row.child(7),
                        context.styles.shell.editor.tab_close,
                        kpui::prelude::IconId::Close,
                        context.styles.text.dim,
                        remove_action,
                        (SemanticRole::Button, &remove_label),
                    );
                });
            });
        }
        let more_label = tr("welcome-recent-more");
        emit_action_row(
            writer,
            context,
            node.child(99),
            KodeIcon::MoreHorizontal,
            &more_label,
            command_action(context, Command::ToggleProjectPopup),
        );
    });
}

/// Emits instant Theme (`Dark / Light / HC`) and Language (`zh-CN / en-US`) switchers.
fn emit_quick_setup_section(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let heading = tr("welcome-section-setup");
    let theme_label = tr("welcome-theme-label");
    let lang_label = tr("welcome-language-label");
    let styles = &context.styles.shell.settings;
    let active_theme = context.shell.settings.v5.selected_theme_id.as_str();
    let active_locale = app_locale();

    writer.container(node, styles.section_card, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &heading);
        writer.container(node.child(2), styles.setting_row, |writer| {
            writer.text_styled(node.child(3), context.styles.text.body, &theme_label);
            writer.container(node.child(4), styles.header_group, |writer| {
                let presets: [(u8, KodeThemeId, &str); 3] = [
                    (0, KodeThemeId::Dark, "welcome-theme-dark"),
                    (4, KodeThemeId::Light, "welcome-theme-light"),
                    (3, KodeThemeId::ContrastDark, "welcome-theme-hc"),
                ];
                for (pos, (idx, preset_id, label_key)) in presets.into_iter().enumerate() {
                    let selected = active_theme == preset_id.id();
                    let label = tr(label_key);
                    let action = context
                        .routes
                        .settings_h3
                        .bind(SettingsH3Action::SetThemePreset(idx).encode());
                    emit_pill_button(writer, context, node.child(10 + pos as u64), &label, selected, action);
                }
            });
        });
        writer.container(node.child(20), styles.setting_row, |writer| {
            writer.text_styled(node.child(21), context.styles.text.body, &lang_label);
            writer.container(node.child(22), styles.header_group, |writer| {
                let langs: [(u8, LocaleId, &str); 2] = [
                    (0, LocaleId::ZhCn, "welcome-language-zh"),
                    (1, LocaleId::EnUs, "welcome-language-en"),
                ];
                for (pos, (idx, locale_id, label_key)) in langs.into_iter().enumerate() {
                    let selected = active_locale == locale_id;
                    let label = tr(label_key);
                    let action = context
                        .routes
                        .settings_h3
                        .bind(SettingsH3Action::SetLocale(idx).encode());
                    emit_pill_button(writer, context, node.child(30 + pos as u64), &label, selected, action);
                }
            });
        });
        let startup_label = tr("common-startup-label");
        let active_startup = crate::workbench_app::startup_view::StartupViewMode::from_jsonc_source(
            &context.shell.settings.jsonc_source,
        )
        .unwrap_or_default();
        writer.container(node.child(40), styles.setting_row, |writer| {
            writer.text_styled(node.child(41), context.styles.text.body, &startup_label);
            writer.container(node.child(42), styles.header_group, |writer| {
                for (pos, mode) in crate::workbench_app::startup_view::StartupViewMode::ALL.into_iter().enumerate() {
                    let label = tr(mode.label_key());
                    let action = context.routes.welcome_action.bind(
                        crate::workbench_app::startup_view::WelcomeRouteAction::SetStartupView(pos as u8).encode(),
                    );
                    emit_pill_button(writer, context, node.child(50 + pos as u64), &label, active_startup == mode, action);
                }
            });
        });
    });
}

/// Emits common shortcut hints dynamically resolved from the active keymap.
fn emit_shortcuts_section(writer: &mut SlotWriter, context: &RenderContext<'_>, node: NodeKey) {
    let heading = tr("welcome-section-shortcuts");
    let styles = &context.styles.shell.settings;
    let entries: [(&str, &str); 6] = [
        ("welcome-shortcut-search", "search.everywhere"),
        ("welcome-shortcut-files", "quickopen.files"),
        ("welcome-shortcut-actions", "quickopen.actions"),
        ("welcome-shortcut-settings", "view.settings"),
        ("welcome-shortcut-project", "view.toggle_left_dock"),
        ("welcome-shortcut-terminal", "view.toggle_bottom_dock"),
    ];

    writer.container(node, styles.section_card, |writer| {
        writer.text_styled(node.child(1), context.styles.text.title, &heading);
        for (idx, (label_key, cmd_id)) in entries.into_iter().enumerate() {
            let label = tr(label_key);
            let badge = effective_shortcut_for_command(cmd_id).unwrap_or("-");
            let row = node.child(10 + idx as u64);
            writer.container(row, styles.setting_row, |writer| {
                writer.text_styled(row.child(1), context.styles.text.body, &label);
                writer.text_styled(row.child(2), context.styles.text.dim, badge);
            });
        }
    });
}

/// Strips Windows extended-length verbatim prefixes and left-elides oversized workspace paths.
fn format_recent_path(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let stripped = normalized
        .strip_prefix("//?/")
        .unwrap_or(&normalized);
    let chars: Vec<char> = stripped.chars().collect();
    if chars.len() <= MAX_PATH_CHARS {
        return stripped.to_owned();
    }
    let tail: String = chars[chars.len() - (MAX_PATH_CHARS - 1)..].iter().collect();
    format!("…{tail}")
}

/// Emits one icon+label interactive row with explicit button accessibility semantics.
fn emit_action_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    icon: KodeIcon,
    label: &str,
    action: BoundAction,
) {
    writer.begin_container(node, context.styles.shell.controls.menu_item);
    writer.on_click(action);
    writer.a11y(SemanticRole::Button, label);
    writer.icon_source(node.child(1), icon.source(), context.styles.text.accent);
    writer.text_styled(node.child(2), context.styles.text.body, label);
    writer.end();
}

/// Emits an auto-sized button sized to its localized label so long `en-US` text never clips.
fn emit_pill_button(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    selected: bool,
    action: BoundAction,
) {
    let btn_style = context.styles.shell.controls.button_for(label, selected);
    let fg_style = if selected {
        context.styles.text.white
    } else {
        context.styles.text.body
    };
    writer.begin_container(node, btn_style);
    writer.on_click(action);
    writer.a11y(SemanticRole::ToggleButton, label);
    writer.text_styled(node.child(1), fg_style, label);
    writer.end();
}

#[cfg(test)]
mod tests {
    use super::format_recent_path;

    #[test]
    fn formats_recent_paths_without_verbatim_prefix_and_elides_long_paths() {
        assert_eq!(
            format_recent_path(r"\\?\C:\kong\kpui"),
            "C:/kong/kpui"
        );
        let long = format_recent_path(
            "//?/C:/Users/example/Documents/very/deep/nested/workspace/project-name",
        );
        assert!(long.starts_with('…'));
        assert!(long.ends_with("workspace/project-name"));
        assert!(!long.contains("//?/"));
    }
}
