// @author kongweiguang
#![deny(unsafe_code)]

//! Built-in 6-family × 2-polarity Kode theme identifiers and derived `KodePalette`.

use kpui::kit::{ThemeColor, ThemeTokenId, mix, with_alpha};
use kpui::prelude::{Color, Palette};

use crate::icons::palette::IconPalette;

use super::kode_theme_family::KodeThemeFamily;
use super::kode_theme_presets::{
    ansi_dark, ansi_light, claude_dark_tokens, fleet_dark_tokens, idea_dark_tokens,
    kode_dark_tokens, obsidian_dark_tokens, zed_dark_tokens,
};
use super::kode_theme_presets_light::{
    claude_light_tokens, fleet_light_tokens, idea_light_tokens, kode_light_tokens,
    obsidian_light_tokens, zed_light_tokens,
};

/// Neutral deleted-line foreground tint for dark polarity when no override is configured.
pub(crate) const DELETED_DARK: Color = rgb(0x9D, 0xA1, 0xA8);
/// Neutral deleted-line foreground tint for light polarity when no override is configured.
pub(crate) const DELETED_LIGHT: Color = rgb(0x70, 0x73, 0x7D);

/// Packs opaque hexadecimal RGB channels into premultiplied `Color`.
pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgba8_unpremultiplied(r, g, b, 255)
}

/// Packs straight RGBA8 channels into premultiplied `Color`.
pub(crate) const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::from_rgba8_unpremultiplied(r, g, b, a)
}

/// All 12 built-in theme variants (`6 orthogonal families × Dark/Light`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum KodeThemeId {
    #[default]
    KodeDark,
    IdeaDark,
    FleetDark,
    ClaudeDark,
    ZedDark,
    ObsidianDark,
    KodeLight,
    IdeaLight,
    FleetLight,
    ClaudeLight,
    ZedLight,
    ObsidianLight,
}

impl KodeThemeId {
    /// Complete ordered list of all 12 built-in theme variants (`6 Dark + 6 Light`).
    pub(crate) const ALL: [Self; 12] = [
        Self::KodeDark,
        Self::IdeaDark,
        Self::FleetDark,
        Self::ClaudeDark,
        Self::ZedDark,
        Self::ObsidianDark,
        Self::KodeLight,
        Self::IdeaLight,
        Self::FleetLight,
        Self::ClaudeLight,
        Self::ZedLight,
        Self::ObsidianLight,
    ];

    /// Stable canonical slug persisted in user settings and asset filenames.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::KodeDark => "kode-dark",
            Self::IdeaDark => "idea-dark",
            Self::FleetDark => "fleet-dark",
            Self::ClaudeDark => "claude-dark",
            Self::ZedDark => "zed-dark",
            Self::ObsidianDark => "obsidian-dark",
            Self::KodeLight => "kode-light",
            Self::IdeaLight => "idea-light",
            Self::FleetLight => "fleet-light",
            Self::ClaudeLight => "claude-light",
            Self::ZedLight => "zed-light",
            Self::ObsidianLight => "obsidian-light",
        }
    }

    /// Returns the owning theme family independent of polarity.
    pub(crate) const fn family(self) -> KodeThemeFamily {
        match self {
            Self::KodeDark | Self::KodeLight => KodeThemeFamily::Kode,
            Self::IdeaDark | Self::IdeaLight => KodeThemeFamily::IntellijIdea,
            Self::FleetDark | Self::FleetLight => KodeThemeFamily::Fleet,
            Self::ClaudeDark | Self::ClaudeLight => KodeThemeFamily::Claude,
            Self::ZedDark | Self::ZedLight => KodeThemeFamily::Zed,
            Self::ObsidianDark | Self::ObsidianLight => KodeThemeFamily::Obsidian,
        }
    }

    /// Clean family display name shown in the Theme dropdown (no `Dark`/`Light` suffix).
    pub(crate) const fn display_name(self) -> &'static str {
        self.family().display_name()
    }

    /// Explicit polarity-qualified variant label for diagnostics and catalog metadata.
    pub(crate) const fn variant_name(self) -> &'static str {
        match self {
            Self::KodeDark => "Kode Dark",
            Self::IdeaDark => "IntelliJ IDEA Dark",
            Self::FleetDark => "Fleet Dark",
            Self::ClaudeDark => "Claude Dark",
            Self::ZedDark => "Zed Dark",
            Self::ObsidianDark => "Obsidian Dark",
            Self::KodeLight => "Kode Light",
            Self::IdeaLight => "IntelliJ IDEA Light",
            Self::FleetLight => "Fleet Light",
            Self::ClaudeLight => "Claude Light",
            Self::ZedLight => "Zed Light",
            Self::ObsidianLight => "Obsidian Light",
        }
    }

    /// Parses a persisted slug, legacy Wave 5-7 alias, or bare family slug into a built-in variant.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        let lower = id.trim().to_ascii_lowercase();
        if let Some(found) = Self::ALL.into_iter().find(|theme| theme.id() == lower) {
            return Some(found);
        }
        match lower.as_str() {
            "kode" | "dark" => Some(Self::KodeDark),
            "light" => Some(Self::KodeLight),
            "intellij-idea" | "intellij" | "idea" => Some(Self::IdeaDark),
            "fleet" => Some(Self::FleetDark),
            "claude" | "kode-midnight" => Some(Self::ClaudeDark),
            "kode-paper" => Some(Self::ClaudeLight),
            "zed" | "kode-slate" => Some(Self::ZedDark),
            "kode-mist" => Some(Self::ZedLight),
            "obsidian" | "kode-contrast-dark" => Some(Self::ObsidianDark),
            "kode-contrast-light" => Some(Self::ObsidianLight),
            _ => None,
        }
    }

    /// Returns all 6 variants matching the requested appearance polarity.
    pub(crate) const fn for_polarity(dark: bool) -> [Self; 6] {
        if dark {
            [
                Self::KodeDark,
                Self::IdeaDark,
                Self::FleetDark,
                Self::ClaudeDark,
                Self::ZedDark,
                Self::ObsidianDark,
            ]
        } else {
            [
                Self::KodeLight,
                Self::IdeaLight,
                Self::FleetLight,
                Self::ClaudeLight,
                Self::ZedLight,
                Self::ObsidianLight,
            ]
        }
    }

    /// Returns whether this variant has dark polarity.
    pub(crate) const fn is_dark(self) -> bool {
        matches!(
            self,
            Self::KodeDark
                | Self::IdeaDark
                | Self::FleetDark
                | Self::ClaudeDark
                | Self::ZedDark
                | Self::ObsidianDark
        )
    }

    /// Returns the raw base token table for this preset.
    pub(crate) const fn tokens(self) -> KodeThemeTokens {
        match self {
            Self::KodeDark => kode_dark_tokens(),
            Self::IdeaDark => idea_dark_tokens(),
            Self::FleetDark => fleet_dark_tokens(),
            Self::ClaudeDark => claude_dark_tokens(),
            Self::ZedDark => zed_dark_tokens(),
            Self::ObsidianDark => obsidian_dark_tokens(),
            Self::KodeLight => kode_light_tokens(),
            Self::IdeaLight => idea_light_tokens(),
            Self::FleetLight => fleet_light_tokens(),
            Self::ClaudeLight => claude_light_tokens(),
            Self::ZedLight => zed_light_tokens(),
            Self::ObsidianLight => obsidian_light_tokens(),
        }
    }

    /// Builds the full derived palette for this preset.
    pub(crate) fn build_palette(self) -> KodePalette {
        KodePalette::build(self.tokens())
    }
}

/// User-selected appearance preference supporting OS polarity tracking and custom JSON themes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThemePreference {
    #[default]
    FollowSystem,
    BuiltIn(KodeThemeId),
    Custom {
        name: String,
        json: String,
    },
}

/// 12 canonical syntax-highlighting foreground slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SyntaxPalette {
    pub(crate) kw: Color,
    pub(crate) str_lit: Color,
    pub(crate) ty: Color,
    pub(crate) field: Color,
    pub(crate) iface: Color,
    pub(crate) fn_name: Color,
    pub(crate) num: Color,
    pub(crate) const_val: Color,
    pub(crate) attr: Color,
    pub(crate) builtin: Color,
    pub(crate) macro_name: Color,
    pub(crate) cmt: Color,
}

/// Five-step tinted diff ramp computed over the active card background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DiffShade {
    pub(crate) line: Color,
    pub(crate) word: Color,
    pub(crate) head: Color,
    pub(crate) edge: Color,
    pub(crate) mark: Color,
}

impl DiffShade {
    /// Computes the five-step ramp for a base change hue against `card`.
    pub(crate) fn from_base(base: Color, card: Color, dark: bool) -> Self {
        let (t_line, t_word, t_head, t_edge, t_mark) = if dark {
            (0.21, 0.36, 0.36, 0.46, 0.75)
        } else {
            (0.16, 0.40, 0.30, 0.48, 0.62)
        };
        Self {
            line: mix(base, card, t_line),
            word: mix(base, card, t_word),
            head: mix(base, card, t_head),
            edge: mix(base, card, t_edge),
            mark: mix(base, card, t_mark),
        }
    }
}

/// Raw base colors authored for one Kode theme preset or imported JSON override.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KodeThemeTokens {
    pub(crate) dark: bool,
    pub(crate) stripe_active_bg: Color,
    pub(crate) stripe_active_hover: Color,
    pub(crate) frame: Color,
    pub(crate) chrome: Color,
    pub(crate) card: Color,
    pub(crate) caret_row: Color,
    pub(crate) popup: Color,
    pub(crate) input_bg: Color,
    pub(crate) border: Color,
    pub(crate) divider: Color,
    /// Editor text selection fill (never reused for list rows).
    pub(crate) selected: Color,
    /// Neutral full-row list selection while the owning list has focus.
    pub(crate) list_selected_focused: Color,
    /// Softer neutral list selection used when focus leaves the owning list.
    pub(crate) list_selected_unfocused: Color,
    /// Weakest neutral list hover step, deliberately below unfocused selection.
    pub(crate) list_hover: Color,
    pub(crate) tab_underline: Color,
    pub(crate) text: Color,
    pub(crate) ident: Color,
    pub(crate) muted: Color,
    pub(crate) dim: Color,
    pub(crate) gutter_idle: Color,
    pub(crate) gutter_cur: Color,
    pub(crate) accent: Color,
    pub(crate) accent_fill: Color,
    pub(crate) error: Color,
    pub(crate) close_hover: Color,
    pub(crate) warning: Color,
    pub(crate) git_add: Color,
    pub(crate) git_add_bright: Color,
    pub(crate) git_mod: Color,
    pub(crate) git_rename: Color,
    pub(crate) git_del: Color,
    pub(crate) git_conflict: Color,
    pub(crate) git_merged: Color,
    pub(crate) git_untracked: Color,
    pub(crate) syntax: SyntaxPalette,
    pub(crate) lanes: [Color; 10],
    pub(crate) ansi: [Color; 16],
}

pub(crate) use super::kode_theme_surfaces::SemanticSurfaceOverrides;

/// Fully derived runtime palette including sRGB mixes, diff ramps, ANSI, and 10-lane colors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KodePalette {
    pub(crate) raw: KodeThemeTokens,
    pub(crate) surfaces: SemanticSurfaceOverrides,
    pub(crate) icon_palette: IconPalette,
    pub(crate) tab_fill: Color,
    pub(crate) tab_edge: Color,
    pub(crate) group_bg: Color,
    pub(crate) popup_border: Color,
    pub(crate) shadow: Color,
    pub(crate) scrim: Color,
    pub(crate) scrim_strong: Color,
    pub(crate) hover: Color,
    pub(crate) selected_inactive: Color,
    pub(crate) selected_unfocused: Color,
    pub(crate) current_file: Color,
    pub(crate) selection_inactive: Color,
    pub(crate) search_match: Color,
    pub(crate) search_current: Color,
    pub(crate) scrollbar: Color,
    pub(crate) scrollbar_active: Color,
    pub(crate) diff_add: DiffShade,
    pub(crate) diff_mod: DiffShade,
    pub(crate) diff_del: DiffShade,
    pub(crate) diff_del_text: Color,
}

impl KodePalette {
    /// Derives all interactive, overlay, scrollbar, and diff shades using straight sRGB mixing.
    pub(crate) fn build(raw: KodeThemeTokens) -> Self {
        let dark = raw.dark;
        let ink = if dark { Color::WHITE } else { Color::BLACK };
        let card = raw.card;
        let del_text = if dark { DELETED_DARK } else { DELETED_LIGHT };
        let icon_palette = super::icon_palette::palette_for_tokens(&raw);
        crate::icons::theme::set_active_variant(super::icon_palette::variant_for_tokens(&raw));
        let diff_del = DiffShade {
            mark: mix(raw.git_del, card, if dark { 0.75 } else { 0.62 }),
            ..DiffShade::from_base(del_text, card, dark)
        };
        let sel_inactive_base = mix(ink, card, if dark { 0.12 } else { 0.08 });
        Self {
            raw,
            surfaces: SemanticSurfaceOverrides::default(),
            icon_palette,
            tab_fill: mix(raw.accent_fill, card, if dark { 0.24 } else { 0.10 }),
            tab_edge: mix(raw.accent_fill, card, if dark { 0.60 } else { 0.45 }),
            group_bg: mix(ink, card, if dark { 0.035 } else { 0.030 }),
            popup_border: with_alpha(ink, if dark { 0.09 } else { 0.08 }),
            shadow: with_alpha(Color::BLACK, if dark { 0.48 } else { 0.14 }),
            scrim: with_alpha(Color::BLACK, if dark { 0.40 } else { 0.08 }),
            scrim_strong: with_alpha(Color::BLACK, if dark { 0.50 } else { 0.30 }),
            hover: raw.list_hover,
            selected_inactive: mix(ink, card, if dark { 0.12 } else { 0.07 }),
            selected_unfocused: raw.list_selected_unfocused,
            current_file: with_alpha(ink, if dark { 0.08 } else { 0.07 }),
            selection_inactive: mix(raw.selected, sel_inactive_base, 0.30),
            search_match: with_alpha(raw.git_add, if dark { 0.34 } else { 0.24 }),
            search_current: with_alpha(raw.git_add, if dark { 0.62 } else { 0.46 }),
            scrollbar: with_alpha(ink, if dark { 0.16 } else { 0.18 }),
            scrollbar_active: with_alpha(ink, if dark { 0.32 } else { 0.36 }),
            diff_add: DiffShade::from_base(raw.git_add, card, dark),
            diff_mod: DiffShade::from_base(raw.git_mod, card, dark),
            diff_del,
            diff_del_text: del_text,
        }
    }

    /// Attaches plugin-authored semantic surface overrides while keeping derived mixes intact.
    pub(crate) fn with_surfaces(mut self, surfaces: SemanticSurfaceOverrides) -> Self {
        self.surfaces = surfaces;
        self
    }

    /// Returns the resolved titlebar background color.
    pub(crate) const fn titlebar_bg(&self) -> Color { self.surfaces.titlebar_bg(&self.raw) }
    /// Returns the resolved statusbar background color.
    pub(crate) const fn statusbar_bg(&self) -> Color { self.surfaces.statusbar_bg(&self.raw) }
    /// Returns the resolved sidebar background color.
    pub(crate) const fn sidebar_bg(&self) -> Color { self.surfaces.sidebar_bg(&self.raw) }
    /// Returns the resolved bottom/secondary panel background color.
    pub(crate) const fn panel_bg(&self) -> Color { self.surfaces.panel_bg(&self.raw) }
    /// Returns the resolved editor background color.
    pub(crate) const fn editor_bg(&self) -> Color { self.surfaces.editor_bg(&self.raw) }
    /// Returns the resolved accent hover color.
    pub(crate) const fn accent_hover(&self) -> Color { self.surfaces.accent_hover(&self.raw) }

    /// Projects this palette into `kpui_kit`'s canonical 64-slot `ThemeColor`.
    pub(crate) fn to_kpui_theme_color(&self) -> ThemeColor {
        let base = if self.raw.dark {
            ThemeColor::dark()
        } else {
            ThemeColor::light()
        };
        let r = &self.raw;
        base.with_chrome(self.sidebar_bg())
            .with_slot(ThemeColor::SLOT_FRAME, r.frame)
            .with_slot(ThemeColor::SLOT_CARD, self.editor_bg())
            .with_slot(ThemeColor::SLOT_POPUP, r.popup)
            .with_slot(ThemeColor::SLOT_BORDER, r.border)
            .with_slot(ThemeColor::SLOT_DIVIDER, r.divider)
            .with_slot(ThemeColor::SLOT_FOCUS_RING, r.accent)
            .with_slot(ThemeColor::SLOT_TEXT, r.text)
            .with_slot(ThemeColor::SLOT_MUTED, r.muted)
            .with_slot(ThemeColor::SLOT_DIM, r.dim)
            .with_slot(ThemeColor::SLOT_TEXT_ON_ACCENT, Color::WHITE)
            .with_slot(ThemeColor::SLOT_ACCENT, r.accent)
            .with_slot(ThemeColor::SLOT_ACCENT_FILL, r.accent_fill)
            .with_slot(ThemeColor::SLOT_ACCENT_HOVER, self.accent_hover())
            .with_slot(ThemeColor::SLOT_SELECTION, r.selected)
            .with_slot(ThemeColor::SLOT_ROW_HOVER, self.hover)
            .with_slot(ThemeColor::SLOT_ERROR, r.error)
            .with_slot(ThemeColor::SLOT_WARNING, r.warning)
            .with_slot(ThemeColor::SLOT_SUCCESS, r.git_add)
            .with_slot(ThemeColor::SLOT_INFO, r.accent)
            .with_slot(ThemeColor::SLOT_STATUS_MODIFIED, r.git_mod)
            .with_slot(ThemeColor::SLOT_STATUS_ADDED, r.git_add)
            .with_slot(ThemeColor::SLOT_STATUS_DELETED, r.git_del)
            .with_slot(ThemeColor::SLOT_STATUS_CONFLICT, r.git_conflict)
            .with_slot(ThemeColor::SLOT_STATUS_UNTRACKED, r.git_untracked)
            .with_slot(ThemeColor::SLOT_TAB_FILL, self.tab_fill)
            .with_slot(ThemeColor::SLOT_SCROLLBAR_THUMB, self.scrollbar)
            .with_slot(ThemeColor::SLOT_SCROLLBAR_DRAG, self.scrollbar_active)
            .with_slot(ThemeColor::SLOT_SCRIM, self.scrim)
            .with_slot(ThemeColor::SLOT_CARET, r.text)
            .with_slot(ThemeColor::SLOT_SYNTAX_KEYWORD, r.syntax.kw)
            .with_slot(ThemeColor::SLOT_SYNTAX_FN, r.syntax.fn_name)
            .with_slot(ThemeColor::SLOT_SYNTAX_TYPE, r.syntax.ty)
            .with_slot(ThemeColor::SLOT_SYNTAX_STRING, r.syntax.str_lit)
            .with_slot(ThemeColor::SLOT_SYNTAX_NUMBER, r.syntax.num)
            .with_slot(ThemeColor::SLOT_SYNTAX_COMMENT, r.syntax.cmt)
            .with_slot(ThemeColor::SLOT_SYNTAX_OPERATOR, r.syntax.field)
            .with_slot(ThemeColor::SLOT_SYNTAX_VAR, r.text)
            .with_slot(ThemeColor::SLOT_SYNTAX_CONST, r.syntax.const_val)
            .with_slot(ThemeColor::SLOT_SYNTAX_ATTR, r.syntax.attr)
            .with_slot(ThemeColor::SLOT_SYNTAX_PUNCT, r.muted)
            .with_slot(ThemeColor::SLOT_SYNTAX_ESCAPE, r.syntax.macro_name)
            .with_slot(ThemeColor::SLOT_ANSI_BLACK, r.ansi[0])
            .with_slot(ThemeColor::SLOT_ANSI_RED, r.ansi[1])
            .with_slot(ThemeColor::SLOT_ANSI_GREEN, r.ansi[2])
            .with_slot(ThemeColor::SLOT_ANSI_YELLOW, r.ansi[3])
            .with_slot(ThemeColor::SLOT_ANSI_BLUE, r.ansi[4])
            .with_slot(ThemeColor::SLOT_ANSI_MAGENTA, r.ansi[5])
            .with_slot(ThemeColor::SLOT_ANSI_CYAN, r.ansi[6])
            .with_slot(ThemeColor::SLOT_ANSI_WHITE, r.ansi[7])
    }

    /// Exports the 64-slot palette into a `kpui::style::Palette`.
    pub(crate) fn to_kpui_palette(&self) -> Palette {
        let mut palette = self.to_kpui_theme_color().to_palette();
        let _ = palette.set(ThemeTokenId::BACKGROUND, self.raw.frame);
        palette
    }

    /// Returns the icon color tokens harmonized with this theme palette.
    pub(crate) const fn icon_palette(&self) -> IconPalette {
        self.icon_palette
    }
}

/// Ensures dark/light ANSI presets remain reachable from sibling modules.
pub(crate) const fn default_ansi(dark: bool) -> [Color; 16] {
    if dark { ansi_dark() } else { ansi_light() }
}
