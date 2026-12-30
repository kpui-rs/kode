// @author kongweiguang
#![deny(unsafe_code)]

//! Extended `ThemeTokenId` slots (`64..88`) and live `Palette` projection for plugin themes.
//!
//! Rationale: `kpui_kit::ThemeColor` owns canonical slots `0..64`, while `kpui_style::Palette`
//! allows `0..512`. Extending with Kode-specific surface slots lets a single token-backed
//! `ChromeStyles` resolve every plugin theme's custom palette LIVE via `AppRuntime::set_palette`
//! without rebuilding `StyleTable` or regressing any of the 12 built-in literal presets.

use kpui::kit::{ThemeTokenId, mix};
use kpui::prelude::Palette;

use crate::theme::KodePalette;
use crate::theme::compat_colors::compat_accent_tints;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::WorkbenchState;

/// Kode-specific palette token slots (`64..88`) complementing `ThemeColor` (`0..64`).
pub(crate) struct KodeThemeSlots;

impl KodeThemeSlots {
    pub(crate) const TITLEBAR_BG: ThemeTokenId = ThemeTokenId(64);
    pub(crate) const STATUSBAR_BG: ThemeTokenId = ThemeTokenId(65);
    pub(crate) const SIDEBAR_BG: ThemeTokenId = ThemeTokenId(66);
    pub(crate) const PANEL_BG: ThemeTokenId = ThemeTokenId(67);
    pub(crate) const EDITOR_BG: ThemeTokenId = ThemeTokenId(68);
    pub(crate) const CARET_ROW: ThemeTokenId = ThemeTokenId(69);
    pub(crate) const INPUT_BG: ThemeTokenId = ThemeTokenId(70);
    pub(crate) const SELECTION_FG: ThemeTokenId = ThemeTokenId(71);
    pub(crate) const ACCENT_HOVER: ThemeTokenId = ThemeTokenId(72);
    pub(crate) const ACCENT_ACTIVE: ThemeTokenId = ThemeTokenId(73);
    pub(crate) const ACCENT_SOFT: ThemeTokenId = ThemeTokenId(74);
    pub(crate) const ACTIVE_SURFACE: ThemeTokenId = ThemeTokenId(75);
    pub(crate) const LIST_SELECTED_FOCUSED: ThemeTokenId = ThemeTokenId(76);
    pub(crate) const LIST_SELECTED_UNFOCUSED: ThemeTokenId = ThemeTokenId(77);
    pub(crate) const LIST_HOVER: ThemeTokenId = ThemeTokenId(78);
    pub(crate) const STRIPE_ACTIVE_BG: ThemeTokenId = ThemeTokenId(79);
    pub(crate) const STRIPE_ACTIVE_HOVER: ThemeTokenId = ThemeTokenId(80);
    pub(crate) const TAB_UNDERLINE: ThemeTokenId = ThemeTokenId(81);
    pub(crate) const GUTTER_IDLE: ThemeTokenId = ThemeTokenId(82);
    pub(crate) const GUTTER_CUR: ThemeTokenId = ThemeTokenId(83);
    pub(crate) const CLOSE_HOVER: ThemeTokenId = ThemeTokenId(84);
    pub(crate) const EDITOR_SELECTION_BG: ThemeTokenId = ThemeTokenId(85);
    pub(crate) const EDITOR_SELECTION_INACTIVE_BG: ThemeTokenId = ThemeTokenId(86);
    pub(crate) const CHROME_BG: ThemeTokenId = ThemeTokenId(87);
}

/// Projects any `KodePalette` (built-in or plugin-overridden) into a full runtime `Palette`.
pub(crate) fn palette_for_kode_palette(kode: &KodePalette) -> Palette {
    let mut palette = kode.to_kpui_palette();
    let r = &kode.raw;
    let tints = compat_accent_tints(*r);
    let editor_bg = kode.editor_bg();
    let sidebar_bg = kode.sidebar_bg();
    let sel_inactive = mix(r.selected, editor_bg, if r.dark { 0.45 } else { 0.35 });
    let entries = [
        (KodeThemeSlots::TITLEBAR_BG, kode.titlebar_bg()),
        (KodeThemeSlots::STATUSBAR_BG, kode.statusbar_bg()),
        (KodeThemeSlots::SIDEBAR_BG, sidebar_bg),
        (KodeThemeSlots::PANEL_BG, kode.panel_bg()),
        (KodeThemeSlots::EDITOR_BG, editor_bg),
        (KodeThemeSlots::CARET_ROW, r.caret_row),
        (KodeThemeSlots::INPUT_BG, r.input_bg),
        (KodeThemeSlots::SELECTION_FG, r.ident),
        (KodeThemeSlots::ACCENT_HOVER, kode.accent_hover()),
        (KodeThemeSlots::ACCENT_ACTIVE, tints.accent_active),
        (KodeThemeSlots::ACCENT_SOFT, tints.accent_soft),
        (KodeThemeSlots::ACTIVE_SURFACE, tints.active_surface),
        (KodeThemeSlots::LIST_SELECTED_FOCUSED, r.list_selected_focused),
        (KodeThemeSlots::LIST_SELECTED_UNFOCUSED, r.list_selected_unfocused),
        (KodeThemeSlots::LIST_HOVER, r.list_hover),
        (KodeThemeSlots::STRIPE_ACTIVE_BG, r.stripe_active_bg),
        (KodeThemeSlots::STRIPE_ACTIVE_HOVER, r.stripe_active_hover),
        (KodeThemeSlots::TAB_UNDERLINE, r.tab_underline),
        (KodeThemeSlots::GUTTER_IDLE, r.gutter_idle),
        (KodeThemeSlots::GUTTER_CUR, r.gutter_cur),
        (KodeThemeSlots::CLOSE_HOVER, r.close_hover),
        (KodeThemeSlots::EDITOR_SELECTION_BG, r.selected),
        (KodeThemeSlots::EDITOR_SELECTION_INACTIVE_BG, sel_inactive),
        (KodeThemeSlots::CHROME_BG, sidebar_bg),
    ];
    for (slot, color) in entries {
        let _ = palette.set(slot, color);
    }
    palette
}

/// Resolves the live runtime `Palette` for the currently selected built-in or plugin theme.
pub(crate) fn active_palette_for_state(
    controller: &KodeWorkbench,
    state: &WorkbenchState,
) -> Palette {
    let selected_id = &state.shell.settings.v5.selected_theme_id;
    if let Some(entry) = controller.plugin_snapshot().find_plugin_theme(selected_id) {
        return palette_for_kode_palette(&entry.palette);
    }
    let preset = crate::theme::KodeThemeId::from_id(selected_id)
        .unwrap_or_else(|| state.shell.theme.preset());
    super::palette_for_preset(preset)
}
