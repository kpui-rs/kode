// @author kongweiguang
#![deny(unsafe_code)]

//! Reusable IDEA-grade dropdown trigger and unclipped floating popup list for Settings.

use kpui::kit::Anchored;
use kpui::prelude::{BoundAction, NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};

use super::super::super::common::{RenderContext, command_action, key};
use super::super::context_menu::solve_anchor_point;
use super::schema::SettingsPageId;
use super::scroll;
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::layout::settings_styles::{
    DROPDOWN_HEIGHT_PX, DROPDOWN_OPTION_H_PX, DROPDOWN_WIDTH_PX,
};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::{SettingsH3Action, settings_draft as actions};
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::shell_state::{
    ConfirmCloseChoice, TerminalShellChoice, UI_FONT_SIZE_PRESETS, UI_ZOOM_PRESETS,
};
use kode_core::workbench::MONO_FONT_PRESETS;

/// Single active open dropdown inside the Settings overlay.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsDropdownId {
    UiZoom = 0,
    UiFontSize = 1,
    UiLanguage = 2,
    RenderWhitespace = 3,
    CursorStyle = 4,
    EditorFontFamily = 5,
    TerminalShell = 6,
    TerminalCloseConfirm = 7,
    KeymapPreset = 8,
}

impl SettingsDropdownId {
    /// Decodes a compact route payload without panicking on unknown IDs.
    pub(crate) const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::UiZoom),
            1 => Some(Self::UiFontSize),
            2 => Some(Self::UiLanguage),
            3 => Some(Self::RenderWhitespace),
            4 => Some(Self::CursorStyle),
            5 => Some(Self::EditorFontFamily),
            6 => Some(Self::TerminalShell),
            7 => Some(Self::TerminalCloseConfirm),
            8 => Some(Self::KeymapPreset),
            _ => None,
        }
    }

    /// Returns the page that owns this dropdown so page navigation cannot show stale popups.
    pub(crate) const fn page(self) -> SettingsPageId {
        match self {
            Self::UiZoom | Self::UiFontSize | Self::UiLanguage => SettingsPageId::AppearanceGeneral,
            Self::RenderWhitespace | Self::CursorStyle => SettingsPageId::EditorGeneral,
            Self::EditorFontFamily => SettingsPageId::EditorFontTabs,
            Self::TerminalShell | Self::TerminalCloseConfirm => SettingsPageId::ToolsTerminal,
            Self::KeymapPreset => SettingsPageId::KeymapOverview,
        }
    }
}

/// One selectable option displayed inside an open Settings dropdown list.
pub(super) struct DropdownOption {
    pub(super) label: String,
    pub(super) active: bool,
    pub(super) action: BoundAction,
}

/// Emits the compact `208×28px` IDEA-style dropdown trigger button.
pub(crate) fn emit_trigger(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    id: SettingsDropdownId,
    current_label: &str,
    a11y_label: &str,
) {
    let dd = &context.styles.shell.settings.dropdown;
    let open = context.shell.settings.open_dropdown == Some(id);
    writer.begin_container(node, if open { dd.trigger_open } else { dd.trigger });
    writer.on_click(super::route(context, actions::TOGGLE_DROPDOWN | id as u64));
    writer.a11y(SemanticRole::Button, a11y_label);
    writer.container(node.child(1), dd.trigger_label, |writer| {
        writer.text_styled(
            node.child(1).child(1),
            context.styles.text.body,
            current_label,
        );
    });
    writer.container(node.child(2), dd.trigger_chevron, |writer| {
        writer.icon_source(
            node.child(2).child(1),
            KodeIcon::ChevronDown.source(),
            context.styles.text.muted,
        );
    });
    writer.end();
}

/// Emits the transparent click-to-dismiss backdrop and anchored popup menu above the Settings card.
pub(super) fn emit_active_popup(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    page: SettingsPageId,
) {
    let Some(id) = context.shell.settings.open_dropdown else {
        return;
    };
    if id.page() != page {
        return;
    }
    let options = build_options(context, id);
    if options.is_empty() {
        return;
    }
    let dd = &context.styles.shell.settings.dropdown;
    let popup_h = options.len() as f32 * (DROPDOWN_OPTION_H_PX + 2.0) + 8.0;
    let anchor = trigger_rect(context, id);
    let offset = solve_anchor_point(
        anchor,
        Size::new(Px(DROPDOWN_WIDTH_PX), Px(popup_h)),
        context.viewport,
        context.shell.scale_factor,
    );

    let scrim = key("kode/settings/dropdown_scrim");
    writer.begin_container(scrim, dd.popup_scrim);
    let _ = Anchored::apply_box(
        writer,
        0.0,
        0.0,
        context.viewport.width.0.max(1.0),
        context.viewport.height.0.max(1.0),
    );
    writer.on_click(super::route(context, actions::CLOSE_DROPDOWN));

    let menu = key("kode/settings/dropdown_menu");
    writer.begin_container(menu, dd.popup_card);
    let _ = Anchored::apply_offset(writer, offset.x.0, offset.y.0);
    for (idx, opt) in options.iter().enumerate() {
        let item = menu.child(1 + idx as u64);
        writer.begin_container(
            item,
            if opt.active {
                dd.option_row_active
            } else {
                dd.option_row
            },
        );
        writer.on_click(opt.action);
        writer.a11y(SemanticRole::ListItem, &opt.label);
        writer.container(item.child(1), dd.option_check, |writer| {
            if opt.active {
                writer.icon_source(
                    item.child(1).child(1),
                    KodeIcon::Check.source(),
                    context.styles.text.accent,
                );
            }
        });
        writer.text_styled(item.child(2), context.styles.text.body, &opt.label);
        writer.end();
    }
    writer.end();
    writer.end();
}

/// Computes the deterministic screen rect of the right-aligned trigger so menus never drift.
fn trigger_rect(context: &RenderContext<'_>, id: SettingsDropdownId) -> Rect<Px> {
    let vw = context.viewport.width.0;
    let vh = context.viewport.height.0;
    let dialog_w = (vw - 24.0).clamp(0.0, 960.0);
    let dialog_h = (vh - 24.0).clamp(0.0, 640.0);
    let dialog_x = ((vw - dialog_w) * 0.5).max(0.0);
    let dialog_y = ((vh - dialog_h) * 0.5).max(0.0);
    let pane_x = dialog_x + 1.0 + 240.0 + 1.0;
    let pane_w = (dialog_w - 2.0 - 240.0 - 1.0).max(DROPDOWN_WIDTH_PX);
    let trigger_x = if matches!(id, SettingsDropdownId::KeymapPreset) {
        pane_x + 16.0
    } else {
        pane_x + pane_w - 16.0 - DROPDOWN_WIDTH_PX
    };
    let scroll_px = context.shell.w6.settings_body_scroll as f32 * scroll::SCROLL_STEP_PX;
    let base_y = dialog_y + 1.0 + 36.0 + 40.0 + 12.0 - scroll_px;
    let offset_y = match id {
        SettingsDropdownId::UiZoom => 188.0,
        SettingsDropdownId::UiFontSize => 244.0,
        SettingsDropdownId::UiLanguage => 356.0,
        SettingsDropdownId::RenderWhitespace => 216.0,
        SettingsDropdownId::CursorStyle => 272.0,
        SettingsDropdownId::EditorFontFamily => 160.0,
        SettingsDropdownId::TerminalShell => 48.0,
        SettingsDropdownId::TerminalCloseConfirm => 104.0,
        SettingsDropdownId::KeymapPreset => 2.0,
    };
    let max_y = (dialog_y + dialog_h - 48.0 - DROPDOWN_HEIGHT_PX).max(dialog_y);
    let trigger_y = (base_y + offset_y).clamp(dialog_y + 76.0, max_y);
    Rect {
        origin: Point::new(Px(trigger_x), Px(trigger_y)),
        size: Size::new(Px(DROPDOWN_WIDTH_PX), Px(DROPDOWN_HEIGHT_PX)),
    }
}

/// Builds the localized option list for whichever dropdown is currently open.
fn build_options(context: &RenderContext<'_>, id: SettingsDropdownId) -> Vec<DropdownOption> {
    let settings = context.shell.settings.settings_view();
    let h3 = |act: SettingsH3Action| super::widgets::h3_action(context, act);
    match id {
        SettingsDropdownId::UiZoom => UI_ZOOM_PRESETS
            .into_iter()
            .enumerate()
            .map(|(idx, pct)| DropdownOption {
                label: format!("{pct}%"),
                active: settings.v5.ui_scale_pct == pct,
                action: h3(SettingsH3Action::SetUiZoom(idx as u8)),
            })
            .collect(),
        SettingsDropdownId::UiFontSize => UI_FONT_SIZE_PRESETS
            .into_iter()
            .enumerate()
            .map(|(idx, px)| DropdownOption {
                label: format!("{px} px"),
                active: settings.v5.ui_font_size == px,
                action: h3(SettingsH3Action::SetUiFontSize(idx as u8)),
            })
            .collect(),
        SettingsDropdownId::UiLanguage => {
            let locale = super::pages_idea::draft_locale(settings);
            vec![
                DropdownOption {
                    label: tr("settings-ui-language-chinese"),
                    active: locale == "zh-CN",
                    action: h3(SettingsH3Action::SetLocale(0)),
                },
                DropdownOption {
                    label: tr("settings-ui-language-english"),
                    active: locale == "en-US",
                    action: h3(SettingsH3Action::SetLocale(1)),
                },
            ]
        }
        other => build_secondary_options(context, other),
    }
}

/// Builds option lists for editor, terminal, and keymap dropdowns.
fn build_secondary_options(
    context: &RenderContext<'_>,
    id: SettingsDropdownId,
) -> Vec<DropdownOption> {
    let settings = context.shell.settings.settings_view();
    let h3 = |act: SettingsH3Action| super::widgets::h3_action(context, act);
    match id {
        SettingsDropdownId::RenderWhitespace => [
            ("none", "settings-whitespace-none"),
            ("selection", "settings-whitespace-selection"),
            ("all", "settings-whitespace-all"),
        ]
        .into_iter()
        .enumerate()
        .map(|(idx, (value, key_name))| DropdownOption {
            label: tr(key_name),
            active: settings.v5.render_whitespace == value,
            action: h3(SettingsH3Action::SetRenderWhitespace(idx as u8)),
        })
        .collect(),
        SettingsDropdownId::CursorStyle => [
            ("line", "settings-cursor-style-line"),
            ("block", "settings-cursor-style-block"),
            ("underline", "settings-cursor-style-underline"),
        ]
        .into_iter()
        .enumerate()
        .map(|(idx, (value, key_name))| DropdownOption {
            label: tr(key_name),
            active: settings.v5.cursor_style == value,
            action: h3(SettingsH3Action::SetCursorStyle(idx as u8)),
        })
        .collect(),
        SettingsDropdownId::EditorFontFamily => build_font_family_options(context),
        SettingsDropdownId::TerminalShell => [
            (TerminalShellChoice::Pwsh, Command::SettingsShellPwsh),
            (TerminalShellChoice::Cmd, Command::SettingsShellCmd),
            (TerminalShellChoice::Sh, Command::SettingsShellSh),
        ]
        .into_iter()
        .map(|(choice, cmd)| DropdownOption {
            label: choice.label().to_owned(),
            active: settings.terminal_shell == choice,
            action: command_action(context, cmd),
        })
        .collect(),
        SettingsDropdownId::TerminalCloseConfirm => [
            (ConfirmCloseChoice::Running, Command::SettingsConfirmRunning),
            (ConfirmCloseChoice::Always, Command::SettingsConfirmAlways),
            (ConfirmCloseChoice::Never, Command::SettingsConfirmNever),
        ]
        .into_iter()
        .map(|(choice, cmd)| DropdownOption {
            label: choice.label(),
            active: settings.confirm_close == choice,
            action: command_action(context, cmd),
        })
        .collect(),
        SettingsDropdownId::KeymapPreset => build_keymap_preset_options(context),
        _ => Vec::new(),
    }
}

fn build_font_family_options(context: &RenderContext<'_>) -> Vec<DropdownOption> {
    let settings = context.shell.settings.settings_view();
    let h3 = |act: SettingsH3Action| super::widgets::h3_action(context, act);
    let family = settings.v5.font_config.family.as_str();
    let mut list: Vec<DropdownOption> = MONO_FONT_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| DropdownOption {
            label: (*preset).to_owned(),
            active: family.eq_ignore_ascii_case(preset),
            action: h3(SettingsH3Action::SetFontFamilyPreset(idx as u8)),
        })
        .collect();
    list.push(DropdownOption {
        label: tr("common-settings-custom"),
        active: !settings.v5.font_config.is_builtin_family(),
        action: h3(SettingsH3Action::SetFontFamilyPreset(
            MONO_FONT_PRESETS.len() as u8,
        )),
    });
    list
}

fn build_keymap_preset_options(context: &RenderContext<'_>) -> Vec<DropdownOption> {
    let active_preset = context
        .shell
        .settings
        .draft_session
        .as_ref()
        .map_or(context.shell.w6.keymap_preset, |s| s.keymap_draft.preset);
    KeymapPreset::ALL
        .into_iter()
        .enumerate()
        .map(|(idx, preset)| DropdownOption {
            label: preset.label(),
            active: preset == active_preset,
            action: context.routes.w10.select_keymap_preset.bind(idx as u64),
        })
        .collect()
}
