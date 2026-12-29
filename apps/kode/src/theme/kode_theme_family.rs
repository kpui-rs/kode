// @author kongweiguang
#![deny(unsafe_code)]

//! Orthogonal 6-family theme taxonomy independent of Light/Dark appearance polarity.
//!
//! Each family owns a clean UI label with no `Dark`/`Light` suffix and deterministically resolves
//! to its paired dark or light `KodeThemeId` variant given the active appearance polarity.

use super::kode_themes::KodeThemeId;

/// Six curated built-in theme families shown in Settings -> Appearance -> Color Theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum KodeThemeFamily {
    #[default]
    Kode,
    IntellijIdea,
    Fleet,
    Claude,
    Zed,
    Obsidian,
}

impl KodeThemeFamily {
    /// Complete ordered list of all 6 built-in theme families (zero polarity suffixes).
    pub(crate) const ALL: [Self; 6] = [
        Self::Kode,
        Self::IntellijIdea,
        Self::Fleet,
        Self::Claude,
        Self::Zed,
        Self::Obsidian,
    ];

    /// Stable bare family slug accepted in `settings.jsonc` and routing.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Kode => "kode",
            Self::IntellijIdea => "intellij-idea",
            Self::Fleet => "fleet",
            Self::Claude => "claude",
            Self::Zed => "zed",
            Self::Obsidian => "obsidian",
        }
    }

    /// Clean user-facing family name shown in the Theme dropdown with no `Dark`/`Light` suffix.
    pub(crate) const fn display_name(self) -> &'static str {
        match self {
            Self::Kode => "Kode",
            Self::IntellijIdea => "IntelliJ IDEA",
            Self::Fleet => "Fleet",
            Self::Claude => "Claude",
            Self::Zed => "Zed",
            Self::Obsidian => "Obsidian",
        }
    }

    /// Resolves this family under the given appearance polarity into one of the 12 built-in presets.
    pub(crate) const fn resolve(self, dark: bool) -> KodeThemeId {
        match (self, dark) {
            (Self::Kode, true) => KodeThemeId::KodeDark,
            (Self::Kode, false) => KodeThemeId::KodeLight,
            (Self::IntellijIdea, true) => KodeThemeId::IdeaDark,
            (Self::IntellijIdea, false) => KodeThemeId::IdeaLight,
            (Self::Fleet, true) => KodeThemeId::FleetDark,
            (Self::Fleet, false) => KodeThemeId::FleetLight,
            (Self::Claude, true) => KodeThemeId::ClaudeDark,
            (Self::Claude, false) => KodeThemeId::ClaudeLight,
            (Self::Zed, true) => KodeThemeId::ZedDark,
            (Self::Zed, false) => KodeThemeId::ZedLight,
            (Self::Obsidian, true) => KodeThemeId::ObsidianDark,
            (Self::Obsidian, false) => KodeThemeId::ObsidianLight,
        }
    }

    /// Decodes a compact dropdown row index (`0..6`).
    pub(crate) const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Kode),
            1 => Some(Self::IntellijIdea),
            2 => Some(Self::Fleet),
            3 => Some(Self::Claude),
            4 => Some(Self::Zed),
            5 => Some(Self::Obsidian),
            _ => None,
        }
    }

    /// Parses any canonical variant ID, legacy Wave 5-7 alias, or bare family slug into its family.
    pub(crate) fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "kode" | "kode-dark" | "kode-light" | "dark" | "light" => Some(Self::Kode),
            "intellij-idea" | "intellij" | "idea" | "idea-dark" | "idea-light" => {
                Some(Self::IntellijIdea)
            }
            "fleet" | "fleet-dark" | "fleet-light" => Some(Self::Fleet),
            "claude" | "claude-dark" | "claude-light" | "kode-midnight" | "kode-paper" => {
                Some(Self::Claude)
            }
            "zed" | "zed-dark" | "zed-light" | "kode-slate" | "kode-mist" => Some(Self::Zed),
            "obsidian"
            | "obsidian-dark"
            | "obsidian-light"
            | "kode-contrast-dark"
            | "kode-contrast-light" => Some(Self::Obsidian),
            _ => None,
        }
    }
}
