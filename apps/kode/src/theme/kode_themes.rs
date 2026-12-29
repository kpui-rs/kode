// @author kongweiguang
#![deny(unsafe_code)]

//! Built-in Kode theme identifiers, derived `KodePalette` formulas, and live `ThemeManager`.

use std::sync::Arc;

use kpui::kit::{ThemeColor, ThemeTokenId, mix, with_alpha};
use kpui::prelude::{Color, Palette};

use crate::icons::palette::IconPalette;

use super::kode_theme_presets::{
    ansi_dark, ansi_light, kode_contrast_dark_tokens, kode_contrast_light_tokens, kode_dark_tokens,
    kode_light_tokens, kode_midnight_tokens, kode_mist_tokens, kode_paper_tokens,
    kode_slate_tokens,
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

/// All 8 built-in first-party Kode themes (zero third-party preset names).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum KodeThemeId {
    #[default]
    Dark,
    Midnight,
    Slate,
    ContrastDark,
    Light,
    Paper,
    Mist,
    ContrastLight,
}

impl KodeThemeId {
    /// Complete ordered list of all 8 built-in Kode themes.
    pub(crate) const ALL: [Self; 8] = [
        Self::Dark,
        Self::Midnight,
        Self::Slate,
        Self::ContrastDark,
        Self::Light,
        Self::Paper,
        Self::Mist,
        Self::ContrastLight,
    ];

    /// Stable slug identifier persisted in user settings.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Dark => "kode-dark",
            Self::Midnight => "kode-midnight",
            Self::Slate => "kode-slate",
            Self::ContrastDark => "kode-contrast-dark",
            Self::Light => "kode-light",
            Self::Paper => "kode-paper",
            Self::Mist => "kode-mist",
            Self::ContrastLight => "kode-contrast-light",
        }
    }

    /// Human-readable theme name shown in settings pickers.
    pub(crate) const fn display_name(self) -> &'static str {
        match self {
            Self::Dark => "IDEA Dark",
            Self::Midnight => "Claude Dark",
            Self::Slate => "Zed Dark",
            Self::ContrastDark => "Obsidian Dark",
            Self::Light => "IDEA Light",
            Self::Paper => "Claude Light",
            Self::Mist => "Zed Light",
            Self::ContrastLight => "Obsidian Light",
        }
    }

    /// Parses a persisted theme slug (or curated alias) back into a built-in identifier.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        let lower = id.trim().to_ascii_lowercase();
        if let Some(found) = Self::ALL.into_iter().find(|theme| theme.id() == lower) {
            return Some(found);
        }
        match lower.as_str() {
            "idea-dark" | "dark" => Some(Self::Dark),
            "claude-dark" => Some(Self::Midnight),
            "zed-dark" => Some(Self::Slate),
            "obsidian-dark" => Some(Self::ContrastDark),
            "idea-light" | "light" => Some(Self::Light),
            "claude-light" => Some(Self::Paper),
            "zed-light" => Some(Self::Mist),
            "obsidian-light" => Some(Self::ContrastLight),
            _ => None,
        }
    }

    /// Returns the curated theme list matching the requested appearance polarity.
    pub(crate) const fn for_polarity(dark: bool) -> [Self; 4] {
        if dark {
            [Self::Dark, Self::Midnight, Self::Slate, Self::ContrastDark]
        } else {
            [Self::Light, Self::Paper, Self::Mist, Self::ContrastLight]
        }
    }

    /// Returns whether this theme has dark polarity.
    pub(crate) const fn is_dark(self) -> bool {
        matches!(
            self,
            Self::Dark | Self::Midnight | Self::Slate | Self::ContrastDark
        )
    }

    /// Returns the raw base token table for this preset.
    pub(crate) const fn tokens(self) -> KodeThemeTokens {
        match self {
            Self::Dark => kode_dark_tokens(),
            Self::Midnight => kode_midnight_tokens(),
            Self::Slate => kode_slate_tokens(),
            Self::ContrastDark => kode_contrast_dark_tokens(),
            Self::Light => kode_light_tokens(),
            Self::Paper => kode_paper_tokens(),
            Self::Mist => kode_mist_tokens(),
            Self::ContrastLight => kode_contrast_light_tokens(),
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

/// Fully derived runtime palette including sRGB mixes, diff ramps, ANSI, and 10-lane colors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KodePalette {
    pub(crate) raw: KodeThemeTokens,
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

    /// Projects this palette into `kpui_kit`'s canonical 64-slot `ThemeColor`.
    pub(crate) fn to_kpui_theme_color(&self) -> ThemeColor {
        let base = if self.raw.dark {
            ThemeColor::dark()
        } else {
            ThemeColor::light()
        };
        let r = &self.raw;
        base.with_chrome(r.chrome)
            .with_slot(ThemeColor::SLOT_FRAME, r.frame)
            .with_slot(ThemeColor::SLOT_CARD, r.card)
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

/// Holds the active `Arc<KodePalette>` and monotonic revision for paint-only theme swaps.
#[derive(Clone, Debug)]
pub(crate) struct ThemeManager {
    active: Arc<KodePalette>,
    revision: u64,
    last_warning: Option<String>,
}

impl Default for ThemeManager {
    fn default() -> Self {
        Self::new(KodeThemeId::Dark)
    }
}

impl ThemeManager {
    /// Initializes the theme manager with a built-in Kode theme preset.
    pub(crate) fn new(theme: KodeThemeId) -> Self {
        Self {
            active: Arc::new(theme.build_palette()),
            revision: 1,
            last_warning: None,
        }
    }

    /// Returns the active derived palette snapshot.
    pub(crate) fn active(&self) -> &Arc<KodePalette> {
        &self.active
    }

    /// Returns the monotonic theme revision incremented on every successful switch.
    pub(crate) const fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the latest recoverable custom-JSON warning, if any.
    pub(crate) fn last_warning(&self) -> Option<&str> {
        self.last_warning.as_deref()
    }

    /// Applies a built-in preset and bumps the paint-only revision.
    pub(crate) fn select_builtin(&mut self, theme: KodeThemeId) {
        self.active = Arc::new(theme.build_palette());
        self.revision = self.revision.saturating_add(1);
        self.last_warning = None;
    }

    /// Applies OS polarity when following the system appearance.
    pub(crate) fn follow_system(&mut self, os_dark: bool) {
        let preset = if os_dark {
            KodeThemeId::Dark
        } else {
            KodeThemeId::Light
        };
        self.select_builtin(preset);
    }

    /// Applies custom JSON overrides, retaining the previous valid palette on error.
    pub(crate) fn apply_custom_json(&mut self, json: &str) -> bool {
        match super::parse_custom_theme_json(json, &self.active) {
            Ok(palette) => {
                self.active = Arc::new(palette);
                self.revision = self.revision.saturating_add(1);
                self.last_warning = None;
                true
            }
            Err(err) => {
                self.last_warning = Some(err.to_string());
                false
            }
        }
    }
}

/// Ensures dark/light ANSI presets remain reachable from sibling modules.
pub(crate) const fn default_ansi(dark: bool) -> [Color; 16] {
    if dark { ansi_dark() } else { ansi_light() }
}
