// @author kongweiguang

//! Checked v7 style registration and shared layout/paint construction helpers.

pub(crate) mod layout;
pub(crate) mod text;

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

/// Syntax and gutter style tier for one integer editor font size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditorFontTier {
    pub(crate) syntax: text::SyntaxStyles,
    pub(crate) gutter_dim: StyleId,
    pub(crate) gutter_active: StyleId,
}

/// Both appearances are registered up front so a theme click only swaps style sets.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ThemeStyleSets {
    pub(crate) dark: ChromeStyles,
    pub(crate) light: ChromeStyles,
    dark_tiers: [EditorFontTier; EDITOR_FONT_TIER_COUNT],
    light_tiers: [EditorFontTier; EDITOR_FONT_TIER_COUNT],
}

impl ThemeStyleSets {
    /// Selects the active literal token set for emission and headless style verification.
    pub(crate) const fn get(&self, theme: UiTheme) -> &ChromeStyles {
        match theme {
            UiTheme::Dark => &self.dark,
            UiTheme::Light => &self.light,
        }
    }

    /// Selects the pre-registered syntax and gutter tier matching live `editor.fontSize`.
    pub(crate) fn editor_font_tier(&self, theme: UiTheme, font_size: u8) -> &EditorFontTier {
        let clamped = font_size.clamp(MIN_EDITOR_FONT_PX, MAX_EDITOR_FONT_PX);
        let idx = (clamped - MIN_EDITOR_FONT_PX) as usize;
        match theme {
            UiTheme::Dark => &self.dark_tiers[idx],
            UiTheme::Light => &self.light_tiers[idx],
        }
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
    pub(crate) minimap_bands:
        crate::workbench_app::emit::editor::folding_minimap::MinimapBandStyles,
    pub(crate) statusbar: crate::workbench_app::emit::statusbar::styles::StatusbarStyles,
}

/// Registers Dark and Light independently to keep live native theme swaps deterministic.
pub(crate) fn register_styles(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    font_size: Px,
) -> Result<ThemeStyleSets, RegisterError> {
    let dark = register_theme(setup, UiTheme::Dark, font_size)?;
    let light = register_theme(setup, UiTheme::Light, font_size)?;
    let dark_tiers = register_font_tiers(setup, UiTheme::Dark)?;
    let light_tiers = register_font_tiers(setup, UiTheme::Light)?;
    Ok(ThemeStyleSets {
        dark,
        light,
        dark_tiers,
        light_tiers,
    })
}

/// Pre-registers syntax and gutter styles for `10..=24` px so `editor.fontSize` updates live.
fn register_font_tiers(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    theme: UiTheme,
) -> Result<[EditorFontTier; EDITOR_FONT_TIER_COUNT], RegisterError> {
    let colors = theme.colors();
    let mut tiers = Vec::with_capacity(EDITOR_FONT_TIER_COUNT);
    for size in MIN_EDITOR_FONT_PX..=MAX_EDITOR_FONT_PX {
        let px = Px(f32::from(size));
        tiers.push(EditorFontTier {
            syntax: text::register_syntax(setup, colors, px)?,
            gutter_dim: text(setup, colors.gutter_dim, px)?,
            gutter_active: text(setup, colors.gutter_active, px)?,
        });
    }
    tiers.try_into().map_err(|_| RegisterError::RegistryFull)
}

/// Registers one complete token set without sharing literal colors across appearances.
fn register_theme(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    theme: UiTheme,
    font_size: Px,
) -> Result<ChromeStyles, RegisterError> {
    let colors = theme.colors();
    Ok(ChromeStyles {
        shell: layout::register(setup, colors)?,
        text: text::register(setup, colors, font_size)?,
        syntax: text::register_syntax(setup, colors, font_size)?,
        editor_highlights: crate::workbench_app::emit::EditorHighlightStyles::register(
            setup, colors,
        )?,
        ansi_palette: crate::workbench_app::terminal::palette::register_ansi_palette(
            setup, theme, font_size,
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
        minimap_bands:
            crate::workbench_app::emit::editor::folding_minimap::MinimapBandStyles::register(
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

/// Builds a foreground-only text or icon style without an extra background quad.
pub(crate) fn text(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    foreground: Color,
    font_size: Px,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(foreground))
                .with_font_size(font_size),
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
pub(crate) const fn grow() -> Sizing {
    Sizing::Grow {
        weight: 1.0,
        min: None,
        max: None,
    }
}

/// Allows flexible regions to shrink below their intrinsic content size.
pub(crate) const fn grow_min_zero() -> Sizing {
    Sizing::Grow {
        weight: 1.0,
        min: Some(Px(0.0)),
        max: None,
    }
}

/// Clamps flexible modal dimensions to both the viewport and their v7 maximum.
pub(crate) const fn grow_max(maximum: f32) -> Sizing {
    Sizing::Grow {
        weight: 1.0,
        min: Some(Px(0.0)),
        max: Some(Px(maximum)),
    }
}

/// Returns a fixed logical-pixel sizing value.
pub(crate) const fn fixed(value: f32) -> Sizing {
    Sizing::Fixed(Px(value))
}

/// Returns zero padding for compact style declarations.
pub(crate) const fn no_padding() -> Edges<Px> {
    Edges::all(Px(0.0))
}

/// Returns uniform logical-pixel padding.
pub(crate) const fn padding(value: f32) -> Edges<Px> {
    Edges::all(Px(value))
}
