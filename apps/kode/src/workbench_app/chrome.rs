// @author kongweiguang

//! Checked v7 style registration and shared layout/paint construction helpers.

pub(crate) mod layout;
pub(crate) mod plugin_styles;
pub(crate) mod text;
pub(crate) mod tokens;

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, DisplayMode, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, ValueState,
};
use kpui::style::{AlignItems, JustifyContent};
use kpui::types::{Color, Corners};

use super::messages::{WorkbenchMsg, WorkbenchState};
use super::theme::UiTheme;

/// Minimum and maximum pre-registered live editor font size tiers in logical pixels.
const MIN_EDITOR_FONT_PX: u8 = 10;
const MAX_EDITOR_FONT_PX: u8 = 24;
const EDITOR_FONT_TIER_COUNT: usize = (MAX_EDITOR_FONT_PX - MIN_EDITOR_FONT_PX + 1) as usize;

/// Syntax, gutter, and row-height style tier for one integer editor font size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorFontTier {
    pub(crate) row_height_px: f32,
    pub(crate) syntax: text::SyntaxStyles,
    pub(crate) gutter_dim: StyleId,
    pub(crate) gutter_active: StyleId,
    pub(crate) row: StyleId,
    pub(crate) row_active: StyleId,
    pub(crate) gutter: StyleId,
    pub(crate) code_layer: StyleId,
    pub(crate) code_layer_link: StyleId,
    pub(crate) fold_slot: StyleId,
    pub(crate) caret: StyleId,
    pub(crate) sticky_root: StyleId,
    pub(crate) sticky_row: StyleId,
    pub(crate) sticky_gutter: StyleId,
    pub(crate) sticky_code_layer: StyleId,
}

/// All 12 built-in Kode theme variants (`6 families × 2 polarities`) are registered up front so
/// switching themes, UI font sizes (`12..=16 px`), and built-in editor font families hot-swap
/// without restarting.
#[derive(Clone, Debug)]
pub(crate) struct ThemeStyleSets {
    presets: Box<[ChromeStyles; 12]>,
    preset_tiers: Box<[Box<[[EditorFontTier; EDITOR_FONT_TIER_COUNT]; 6]>; 12]>,
    ui_text_tiers: Box<[[text::TextStyles; 5]; 12]>,
    settings_tiers: Box<[[layout::settings_styles::SettingsStyles; 5]; 12]>,
    dock_tiers: Box<[[layout::DockStyles; 5]; 12]>,
    statusbar_tiers: Box<[[crate::workbench_app::emit::statusbar::styles::StatusbarStyles; 5]; 12]>,
    plugin_dynamic: Box<plugin_styles::DynamicPluginStyles>,
}

impl ThemeStyleSets {
    /// Returns the preset index inside `KodeThemeId::ALL` (`0..12`).
    const fn preset_index(preset: crate::theme::KodeThemeId) -> usize {
        match preset {
            crate::theme::KodeThemeId::KodeDark => 0,
            crate::theme::KodeThemeId::IdeaDark => 1,
            crate::theme::KodeThemeId::FleetDark => 2,
            crate::theme::KodeThemeId::ClaudeDark => 3,
            crate::theme::KodeThemeId::ZedDark => 4,
            crate::theme::KodeThemeId::ObsidianDark => 5,
            crate::theme::KodeThemeId::KodeLight => 6,
            crate::theme::KodeThemeId::IdeaLight => 7,
            crate::theme::KodeThemeId::FleetLight => 8,
            crate::theme::KodeThemeId::ClaudeLight => 9,
            crate::theme::KodeThemeId::ZedLight => 10,
            crate::theme::KodeThemeId::ObsidianLight => 11,
        }
    }

    /// Selects the active literal token set for any of the 8 built-in Kode presets.
    #[allow(dead_code, reason = "Retained for callers using default 13px UI typography")]
    pub(crate) fn get_preset(&self, preset: crate::theme::KodeThemeId) -> &ChromeStyles {
        &self.presets[Self::preset_index(preset)]
    }

    /// Selects the theme preset with UI text, Settings, docks, and statusbar scaled to `ui_font_size`.
    pub(crate) fn get_preset_with_ui_font(
        &self,
        preset: crate::theme::KodeThemeId,
        ui_font_size: u8,
    ) -> ChromeStyles {
        let idx = Self::preset_index(preset);
        let tier = ui_font_size.clamp(12, 16).saturating_sub(12) as usize;
        let mut styles = self.presets[idx];
        styles.text = self.ui_text_tiers[idx][tier];
        styles.shell.settings = self.settings_tiers[idx][tier];
        styles.shell.dock = self.dock_tiers[idx][tier];
        styles.statusbar = self.statusbar_tiers[idx][tier];
        styles
    }

    /// Selects the token-backed style set for an active plugin theme over `base_preset`.
    pub(crate) fn get_plugin_theme_styles(
        &self,
        base_preset: crate::theme::KodeThemeId,
        ui_font_size: u8,
    ) -> ChromeStyles {
        let base = self.get_preset_with_ui_font(base_preset, ui_font_size);
        self.plugin_dynamic.apply_onto(base)
    }

    /// Selects the token-backed syntax and gutter tier for an active plugin theme.
    pub(crate) fn plugin_editor_font_tier(&self, font_size: u8) -> &EditorFontTier {
        self.plugin_dynamic.editor_font_tier(font_size)
    }

    /// Selects the pre-registered syntax and gutter tier matching live preset, size, and family.
    pub(crate) fn editor_font_tier_preset(
        &self,
        preset: crate::theme::KodeThemeId,
        font_size: u8,
    ) -> &EditorFontTier {
        let family = super::typography::resolved_code_font_family();
        self.editor_font_tier_for_family(preset, font_size, &family)
    }

    /// Selects the pre-registered syntax and gutter tier for an explicit code font family.
    pub(crate) fn editor_font_tier_for_family(
        &self,
        preset: crate::theme::KodeThemeId,
        font_size: u8,
        family: &str,
    ) -> &EditorFontTier {
        let clamped = font_size.clamp(MIN_EDITOR_FONT_PX, MAX_EDITOR_FONT_PX);
        let idx = (clamped - MIN_EDITOR_FONT_PX) as usize;
        let fam_idx = super::typography::preset_family_index(family);
        &self.preset_tiers[Self::preset_index(preset)][fam_idx][idx]
    }
}

/// Fully registered styles for one appearance.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChromeStyles {
    pub(crate) shell: layout::ShellStyles,
    pub(crate) text: text::TextStyles,
    pub(crate) syntax: text::SyntaxStyles,
    pub(crate) editor_highlights: crate::workbench_app::emit::EditorHighlightStyles,
    pub(crate) ansi_palette: crate::workbench_app::terminal::palette::AnsiPalette,
    pub(crate) search_panel: crate::workbench_app::emit::project::search::styles::SearchPanelStyles,
    pub(crate) lsp_popups: crate::workbench_app::emit::overlays::lsp_popups::LspPopupStyles,
    pub(crate) splitters: crate::workbench_app::input::splitters::SplitterStyles,
    pub(crate) scrollbar: crate::workbench_app::emit::scrollbar::ScrollbarStyles,
    pub(crate) tooltip: crate::workbench_app::emit::overlays::tooltip::TooltipStyles,
    pub(crate) stripe_menu: crate::workbench_app::emit::overlays::stripe_menu::StripeMenuStyles,
    pub(crate) shortcuts_modal:
        crate::workbench_app::emit::overlays::shortcuts_modal::ShortcutsModalStyles,
    pub(crate) statusbar: crate::workbench_app::emit::statusbar::styles::StatusbarStyles,
}

/// Converts a heap-allocated `Vec<T>` into `Box<[T; N]>` in place without touching the stack.
pub(super) fn box_array<T, const N: usize>(vec: Vec<T>) -> Result<Box<[T; N]>, RegisterError> {
    vec.into_boxed_slice()
        .try_into()
        .map_err(|_| RegisterError::RegistryFull)
}

/// Registers all 12 built-in Kode theme variants independently for instant live swaps.
#[inline(never)]
pub(crate) fn register_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    font_size: Px,
) -> Result<ThemeStyleSets, RegisterError> {
    let mut presets = Vec::with_capacity(12);
    let mut preset_tiers = Vec::with_capacity(12);
    let mut ui_text_tiers = Vec::with_capacity(12);
    let mut settings_tiers = Vec::with_capacity(12);
    let mut dock_tiers = Vec::with_capacity(12);
    let mut statusbar_tiers = Vec::with_capacity(12);
    for preset in crate::theme::KodeThemeId::ALL {
        let colors = super::theme::theme_colors_for_preset(preset);
        presets.push(register_theme(setup, preset, font_size)?);
        preset_tiers.push(text::register_family_font_tiers(setup, preset)?);
        ui_text_tiers.push(text::register_ui_tiers(setup, colors, font_size)?);
        settings_tiers.push(text::register_settings_ui_tiers(setup, colors)?);
        dock_tiers.push(text::register_dock_ui_tiers(setup, colors)?);
        statusbar_tiers.push(text::register_statusbar_ui_tiers(setup, colors)?);
    }
    let plugin_dynamic = Box::new(plugin_styles::DynamicPluginStyles::register(setup, font_size)?);
    Ok(ThemeStyleSets {
        presets: box_array(presets)?,
        preset_tiers: box_array(preset_tiers)?,
        ui_text_tiers: box_array(ui_text_tiers)?,
        settings_tiers: box_array(settings_tiers)?,
        dock_tiers: box_array(dock_tiers)?,
        statusbar_tiers: box_array(statusbar_tiers)?,
        plugin_dynamic,
    })
}

/// Registers one complete token set without sharing literal colors across appearances.
fn register_theme(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    preset: crate::theme::KodeThemeId,
    font_size: Px,
) -> Result<ChromeStyles, RegisterError> {
    let colors = super::theme::theme_colors_for_preset(preset);
    let polarity = if preset.is_dark() {
        UiTheme::Dark
    } else {
        UiTheme::Light
    };
    Ok(ChromeStyles {
        shell: layout::register(setup, colors)?,
        text: text::register(setup, colors, font_size)?,
        syntax: text::register_syntax(setup, colors, font_size)?,
        editor_highlights: crate::workbench_app::emit::EditorHighlightStyles::register(
            setup,
            colors,
            preset.is_dark(),
        )?,
        ansi_palette: crate::workbench_app::terminal::palette::register_ansi_palette(
            setup, polarity, font_size,
        )?,
        search_panel:
            crate::workbench_app::emit::project::search::styles::SearchPanelStyles::register(
                setup, colors,
            )?,
        lsp_popups: crate::workbench_app::emit::overlays::lsp_popups::LspPopupStyles::register(
            setup, colors,
        )?,
        splitters: crate::workbench_app::input::splitters::SplitterStyles::register(setup, colors)?,
        scrollbar: crate::workbench_app::emit::scrollbar::ScrollbarStyles::register(setup, colors)?,
        tooltip: crate::workbench_app::emit::overlays::tooltip::TooltipStyles::register(
            setup, colors,
        )?,
        stripe_menu: crate::workbench_app::emit::overlays::stripe_menu::StripeMenuStyles::register(
            setup, colors,
        )?,
        shortcuts_modal:
            crate::workbench_app::emit::overlays::shortcuts_modal::ShortcutsModalStyles::register(
                setup, colors,
            )?,
        statusbar: crate::workbench_app::emit::statusbar::styles::StatusbarStyles::register(
            setup, colors,
        )?,
    })
}

/// Interns one checked style and preserves the application's registration error contract.
pub(crate) fn intern(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    style: StyleEntry,
) -> Result<StyleId, RegisterError> {
    setup
        .intern_style(style)
        .map_err(|_| RegisterError::RegistryFull)
}

/// Builds a flat region with explicit foreground and background tokens.
pub(crate) fn container(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    background: Color,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(background))
                .with_foreground(ColorVal::literal(foreground))
                .with_font_size(font_size),
        ),
    )
}

/// Builds a rounded card with a one-pixel token border.
pub(crate) fn card(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    background: Color,
    foreground: Color,
    font_size: Px,
    border: Color,
    radius: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(background))
                .with_foreground(ColorVal::literal(foreground))
                .with_border_color(ColorVal::literal(border))
                .with_border_widths(Edges::all(Px(1.0)))
                .with_corner_radii(Corners::all(radius))
                .with_font_size(font_size),
        ),
    )
}

/// Builds a foreground-only UI text paint with the requested weight.
///
/// Keeping this as the single UI text builder prevents bold headings from drifting out of
/// sync with body typography whenever font metrics change.
pub(crate) fn ui_text_paint(
    foreground: Color,
    font_size: Px,
    weight: kpui::types::FontWeight,
) -> PaintStyle {
    PaintStyle::new()
        .with_foreground(ColorVal::literal(foreground))
        .with_font_size(font_size)
        .with_font_weight(weight)
}

/// Builds a foreground-only text or icon style without an extra background quad.
pub(crate) fn text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(ui_text_paint(
            foreground,
            font_size,
            kpui::types::FontWeight::NORMAL,
        )),
    )
}

/// Builds a bold foreground-only UI text style for calm Markdown heading hierarchy.
pub(crate) fn text_bold(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(text_bold_paint(foreground, font_size)),
    )
}

/// Returns the exact bold UI paint used by `text_bold` so tests can pin heading emphasis.
pub(crate) fn text_bold_paint(foreground: Color, font_size: Px) -> PaintStyle {
    ui_text_paint(foreground, font_size, kpui::types::FontWeight::BOLD)
}

/// Shared monospace paint builder for regular, bold keyword, and italic comment styles.
///
/// All monospace variants pass through here so family, size, weight, and style stay in one
/// place instead of being duplicated per syntax role.
pub(crate) fn mono_paint(
    foreground: Color,
    font_size: Px,
    weight: kpui::types::FontWeight,
    style: kpui::style::FontStyle,
) -> PaintStyle {
    PaintStyle::new()
        .with_foreground(ColorVal::literal(foreground))
        .with_font_size(font_size)
        .with_font_family(super::typography::code_font_family_spec())
        .with_font_weight(weight)
        .with_font_style(style)
}

/// Returns the exact bold monospace paint used by `mono_bold_text` for keyword emphasis.
pub(crate) fn mono_bold_paint(foreground: Color, font_size: Px) -> PaintStyle {
    mono_paint(
        foreground,
        font_size,
        kpui::types::FontWeight::BOLD,
        kpui::style::FontStyle::Normal,
    )
}

/// Builds a foreground-only monospace text style (`FontFamily::Mono`) for code, gutters, and terminals.
pub(crate) fn mono_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(mono_paint(
            foreground,
            font_size,
            kpui::types::FontWeight::NORMAL,
            kpui::style::FontStyle::Normal,
        )),
    )
}

/// Builds a bold monospace style for code keywords and Markdown headings.
pub(crate) fn mono_bold_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(mono_bold_paint(foreground, font_size)),
    )
}

/// Builds a foreground-only italic monospace text style for comments and docstrings.
pub(crate) fn mono_italic_text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(mono_paint(
            foreground,
            font_size,
            kpui::types::FontWeight::NORMAL,
            kpui::style::FontStyle::Italic,
        )),
    )
}

/// Builds a flat monospace region (`FontFamily::Mono`) with explicit foreground and background tokens.
pub(crate) fn mono_container(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
    background: Color,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(background))
                .with_foreground(ColorVal::literal(foreground))
                .with_font_size(font_size)
                .with_font_family(super::typography::code_font_family_spec()),
        ),
    )
}

/// Creates a flex row with explicit sizing, padding, and cross-axis alignment.
pub(crate) fn row(
    width: Sizing,
    height: Sizing,
    padding: Edges<Px>,
    align: AlignItems,
) -> LayoutStyle {
    LayoutStyle::new()
        .with_display(DisplayMode::FlexRow)
        .with_width(width)
        .with_height(height)
        .with_padding(padding)
        .with_align_items(align)
}

/// Creates a flex column with explicit sizing, padding, and cross-axis alignment.
pub(crate) fn column(
    width: Sizing,
    height: Sizing,
    padding: Edges<Px>,
    align: AlignItems,
) -> LayoutStyle {
    LayoutStyle::new()
        .with_display(DisplayMode::FlexCol)
        .with_width(width)
        .with_height(height)
        .with_padding(padding)
        .with_align_items(align)
}

/// Centers packed children along the main axis, used by modal scrims.
pub(crate) fn centered(mut layout: LayoutStyle) -> LayoutStyle {
    layout = layout.with_justify_content(JustifyContent::Center);
    layout.with_align_items(AlignItems::Center)
}

/// Returns equal-weight growth for flexible workbench regions.
pub(crate) const fn grow() -> Sizing { Sizing::Grow { weight: 1.0, min: None, max: None } }

/// Allows flexible regions to shrink below their intrinsic content size.
pub(crate) const fn grow_min_zero() -> Sizing { Sizing::Grow { weight: 1.0, min: Some(Px(0.0)), max: None } }

/// Clamps flexible modal dimensions to both the viewport and their v7 maximum.
pub(crate) const fn grow_max(maximum: f32) -> Sizing { Sizing::Grow { weight: 1.0, min: Some(Px(0.0)), max: Some(Px(maximum)) } }

/// Returns a fixed logical-pixel sizing value.
pub(crate) const fn fixed(value: f32) -> Sizing { Sizing::Fixed(Px(value)) }

/// Returns zero padding for compact style declarations.
pub(crate) const fn no_padding() -> Edges<Px> { Edges::all(Px(0.0)) }

/// Returns uniform logical-pixel padding.
pub(crate) const fn padding(value: f32) -> Edges<Px> { Edges::all(Px(value)) }
