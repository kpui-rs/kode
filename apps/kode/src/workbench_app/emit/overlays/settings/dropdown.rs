// @author kongweiguang
#![deny(unsafe_code)]

//! Layout-anchored Settings dropdown trigger and unclipped floating popup list.
//!
//! When KPUI reports the trigger's committed `EventCtx::node_bounds`, the popup anchors to that
//! exact rectangle (0.0 px error). When opened programmatically without a prior pointer event,
//! placement falls back to the exact style-constant geometry with a strictly clamped scroll
//! offset — eliminating both the former `UiLanguage` +56 px drift and scroll runaway.

use std::sync::{Mutex, OnceLock};

use kpui::kit::Anchored;
use kpui::prelude::{BoundAction, NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};

use super::super::super::common::{RenderContext, command_action, key};
use super::super::context_menu::{solve_anchor_point, status_bar_safe_viewport};
use super::schema::SettingsPageId;
use super::scroll;
use crate::icons::KodeIcon;
use crate::workbench_app::chrome::tokens::{EXTENDED_UI_ZOOM_PRESETS, ui_scale_metrics};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::Command;
use crate::workbench_app::messages::settings_h3::{SettingsH3Action, settings_draft as actions};
use crate::workbench_app::picker::KeymapPreset;
use crate::workbench_app::shell_state::{
    ConfirmCloseChoice, ShellState, TerminalShellChoice, UI_FONT_SIZE_PRESETS,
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
    Theme = 9,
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
            9 => Some(Self::Theme),
            _ => None,
        }
    }

    /// Returns the page that owns this dropdown so page navigation cannot show stale popups.
    pub(crate) const fn page(self) -> SettingsPageId {
        match self {
            Self::UiZoom | Self::UiFontSize | Self::UiLanguage | Self::Theme => {
                SettingsPageId::AppearanceGeneral
            }
            Self::RenderWhitespace | Self::CursorStyle => SettingsPageId::EditorGeneral,
            Self::EditorFontFamily => SettingsPageId::EditorFontTabs,
            Self::TerminalShell | Self::TerminalCloseConfirm => SettingsPageId::ToolsTerminal,
            Self::KeymapPreset => SettingsPageId::KeymapOverview,
        }
    }

    /// Returns the stable committed `NodeKey` of this dropdown's trigger button.
    #[allow(dead_code, reason = "Used by Gate 4 pointer_bridge EventCtx::node_bounds hook")]
    #[must_use]
    pub(crate) const fn trigger_node_key(self) -> NodeKey {
        let body = NodeKey::from_str("kode/settings/card")
            .child(2)
            .child(2)
            .child(3);
        match self {
            Self::UiZoom => body.child(19),
            Self::UiFontSize => body.child(21),
            Self::UiLanguage => body.child(15),
            Self::Theme => body.child(24),
            Self::RenderWhitespace => body.child(15),
            Self::CursorStyle => body.child(17),
            Self::EditorFontFamily => body.child(15).child(10).child(1),
            Self::TerminalShell => body.child(12),
            Self::TerminalCloseConfirm => body.child(14),
            Self::KeymapPreset => body.child(9).child(1),
        }
    }
}

fn committed_rects_slot() -> &'static Mutex<[Option<Rect<Px>>; 10]> {
    static SLOTS: OnceLock<Mutex<[Option<Rect<Px>>; 10]>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new([None; 10]))
}

/// Records the exact committed KPUI layout rectangle reported by `EventCtx::node_bounds`.
#[allow(dead_code, reason = "Called by Gate 4 pointer_bridge hook and dropdown tests")]
pub(crate) fn record_committed_trigger_rect(id: SettingsDropdownId, rect: Rect<Px>) {
    if let Ok(mut guard) = committed_rects_slot().lock() {
        guard[id as usize] = Some(rect);
    }
}

/// Clears cached committed trigger rects on scroll, resize, close, or test isolation.
#[allow(dead_code, reason = "Called by scroll/close paths and dropdown tests")]
pub(crate) fn clear_committed_trigger_rects() {
    if let Ok(mut guard) = committed_rects_slot().lock() {
        *guard = [None; 10];
    }
}

fn committed_trigger_rect(id: SettingsDropdownId) -> Option<Rect<Px>> {
    committed_rects_slot()
        .lock()
        .ok()
        .and_then(|guard| guard[id as usize])
}

/// One selectable option displayed inside an open Settings dropdown list.
pub(super) struct DropdownOption {
    pub(super) label: String,
    pub(super) active: bool,
    pub(super) action: BoundAction,
}

/// Emits the adaptive dropdown trigger button.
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
    let ui_px = context.shell.settings.settings_view().v5.ui_font_size;
    let m = ui_scale_metrics(ui_px);
    let dd = &context.styles.shell.settings.dropdown;
    let popup_h = options.len() as f32 * (m.dropdown_option_height_px + 2.0) + 8.0;
    let raw_anchor = trigger_rect(context.shell, context.viewport, id);
    // Reserve a crisp 2px gap between the trigger edge and the popup in both flip directions.
    let anchor = Rect {
        origin: Point::new(raw_anchor.origin.x, Px((raw_anchor.origin.y.0 - 2.0).max(0.0))),
        size: Size::new(raw_anchor.size.width, Px(raw_anchor.size.height.0 + 4.0)),
    };
    let offset = solve_anchor_point(
        anchor,
        Size::new(Px(m.dropdown_width_px), Px(popup_h)),
        status_bar_safe_viewport(context.viewport),
        context.shell.scale_factor,
    );

    let scrim = key("kode/settings/dropdown_scrim");
    writer.begin_container(scrim, dd.popup_scrim);
    super::super::mark_scrim_a11y(writer);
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

/// Resolves the trigger button rect from committed layout bounds or exact style-constant geometry.
pub(super) fn trigger_rect(
    shell: &ShellState,
    viewport: Size<Px>,
    id: SettingsDropdownId,
) -> Rect<Px> {
    if let Some(exact) = committed_trigger_rect(id) {
        return exact;
    }
    let ui_px = shell.settings.settings_view().v5.ui_font_size;
    let m = ui_scale_metrics(ui_px);
    let vw = viewport.width.0;
    let vh = viewport.height.0;
    let dialog_w = (vw - scroll::SCRIM_PAD * 2.0).clamp(0.0, scroll::DIALOG_MAX_W);
    let dialog_h = (vh - scroll::SCRIM_PAD * 2.0).clamp(0.0, scroll::DIALOG_MAX_H);
    let dialog_x = ((vw - dialog_w) * 0.5).max(0.0);
    let dialog_y = ((vh - dialog_h) * 0.5).max(0.0);
    let pane_x = dialog_x + 1.0 + scroll::SIDEBAR_W + scroll::DIVIDER_W;
    let pane_w = (dialog_w - scroll::DIALOG_BORDER - scroll::SIDEBAR_W - scroll::DIVIDER_W)
        .max(m.dropdown_width_px);
    let trigger_x = if matches!(id, SettingsDropdownId::KeymapPreset) {
        pane_x + 16.0
    } else {
        pane_x + pane_w - 16.0 - m.dropdown_width_px
    };

    let page = id.page();
    let content_vh = scroll::content_viewport_height(viewport);
    let clamped_scroll_px = scroll::resolve(
        shell.w6.settings_body_scroll,
        scroll::page_height_for_ui(page, ui_px),
        content_vh,
    )
    .offset_px;
    let content_origin_y =
        dialog_y + 1.0 + scroll::TITLEBAR_H + scroll::BREADCRUMB_H - clamped_scroll_px;
    let row_step = m.settings_row_height_px + scroll::GAP;
    let first_row = scroll::section_first_row_offset_y();

    let trigger_top_in_content = match id {
        // Appearance rows: [0] Mode, [1] Theme, [2] Backend, [3] UiZoom, [4] UiFontSize, [5] UiLanguage.
        SettingsDropdownId::Theme => first_row + row_step + row_center_pad(m),
        SettingsDropdownId::UiZoom => first_row + row_step * 3.0 + row_center_pad(m),
        SettingsDropdownId::UiFontSize => first_row + row_step * 4.0 + row_center_pad(m),
        SettingsDropdownId::UiLanguage => first_row + row_step * 5.0 + row_center_pad(m),
        // Editor General rows: [0] wrap, [1] autosave, [2] line numbers, [3] whitespace, [4] cursor.
        SettingsDropdownId::RenderWhitespace => first_row + row_step * 3.0 + row_center_pad(m),
        SettingsDropdownId::CursorStyle => first_row + row_step * 4.0 + row_center_pad(m),
        // Editor Font rows: [0] font size, [1] tab size, [2] font family (trigger at row top).
        SettingsDropdownId::EditorFontFamily => first_row + row_step * 2.0 + 6.0,
        // Terminal rows: [0] shell, [1] confirm close.
        SettingsDropdownId::TerminalShell => first_row + row_center_pad(m),
        SettingsDropdownId::TerminalCloseConfirm => first_row + row_step + row_center_pad(m),
        // Keymap preset summary sits above the first section card.
        SettingsDropdownId::KeymapPreset => scroll::CONTENT_PAD_Y,
    };

    let min_y = dialog_y + 1.0 + scroll::TITLEBAR_H + scroll::BREADCRUMB_H;
    let max_y = (dialog_y + dialog_h - scroll::FOOTER_H - m.dropdown_trigger_height_px).max(min_y);
    let trigger_y = (content_origin_y + trigger_top_in_content).clamp(min_y, max_y);
    Rect {
        origin: Point::new(Px(trigger_x), Px(trigger_y)),
        size: Size::new(Px(m.dropdown_width_px), Px(m.dropdown_trigger_height_px)),
    }
}

fn row_center_pad(m: crate::workbench_app::chrome::tokens::UiScaleMetrics) -> f32 {
    ((m.settings_row_height_px - m.dropdown_trigger_height_px) * 0.5).max(0.0)
}

/// Builds the localized option list for whichever dropdown is currently open.
fn build_options(context: &RenderContext<'_>, id: SettingsDropdownId) -> Vec<DropdownOption> {
    let settings = context.shell.settings.settings_view();
    let h3 = |act: SettingsH3Action| super::widgets::h3_action(context, act);
    match id {
        SettingsDropdownId::Theme => {
            let active_plugin = context
                .plugin_snapshot
                .and_then(|snap| snap.find_plugin_theme(settings.v5.selected_theme_id.as_str()));
            let active_family = active_plugin.is_none().then(|| {
                crate::theme::KodeThemeFamily::from_id(settings.v5.selected_theme_id.as_str())
                    .unwrap_or_default()
            });
            let mut opts: Vec<DropdownOption> = crate::theme::KodeThemeFamily::ALL
                .into_iter()
                .enumerate()
                .map(|(idx, family)| DropdownOption {
                    label: family.display_name().to_owned(),
                    active: active_family == Some(family),
                    action: h3(SettingsH3Action::SetThemeFamily(idx as u8)),
                })
                .collect();
            if let Some(snap) = context.plugin_snapshot {
                let base = crate::workbench_app::messages::settings_draft_plugins::PLUGIN_THEME_BASE;
                opts.extend(snap.plugin_themes().into_iter().enumerate().map(|(idx, entry)| {
                    DropdownOption {
                        label: entry.name.clone(),
                        active: settings.v5.selected_theme_id == entry.id,
                        action: context.routes.settings_h3.bind(base + idx as u64),
                    }
                }));
            }
            opts
        }
        SettingsDropdownId::UiZoom => EXTENDED_UI_ZOOM_PRESETS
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
            let locale = super::pages_workbench::draft_locale(settings);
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
    let custom_active = !settings.v5.font_config.is_builtin_family()
        || crate::workbench_app::messages::settings_h3::settings_draft::is_custom_font_editing(
            &context.shell.settings,
        );
    let family = settings.v5.font_config.family.as_str();
    let mut list: Vec<DropdownOption> = MONO_FONT_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| DropdownOption {
            label: (*preset).to_owned(),
            active: !custom_active && family.eq_ignore_ascii_case(preset),
            action: h3(SettingsH3Action::SetFontFamilyPreset(idx as u8)),
        })
        .collect();
    list.push(DropdownOption {
        label: tr("common-settings-custom"),
        active: custom_active,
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
