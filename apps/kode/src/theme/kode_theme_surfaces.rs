// @author kongweiguang
#![deny(unsafe_code)]

//! Optional semantic surface color overrides authored by plugin `.jsonc` themes.

use kpui::prelude::Color;

use super::compat_colors::compat_accent_tints;
use super::kode_themes::KodeThemeTokens;

/// Per-surface overrides keeping sidebar, panel, editor, titlebar, and statusbar independent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SemanticSurfaceOverrides {
    pub(crate) titlebar_bg: Option<Color>,
    pub(crate) statusbar_bg: Option<Color>,
    pub(crate) sidebar_bg: Option<Color>,
    pub(crate) panel_bg: Option<Color>,
    pub(crate) editor_bg: Option<Color>,
    pub(crate) accent_hover: Option<Color>,
}

impl SemanticSurfaceOverrides {
    /// Resolves the titlebar background color over `raw`.
    pub(crate) const fn titlebar_bg(self, raw: &KodeThemeTokens) -> Color {
        match self.titlebar_bg {
            Some(color) => color,
            None => raw.frame,
        }
    }

    /// Resolves the statusbar background color over `raw`.
    pub(crate) const fn statusbar_bg(self, raw: &KodeThemeTokens) -> Color {
        match self.statusbar_bg {
            Some(color) => color,
            None => raw.chrome,
        }
    }

    /// Resolves the sidebar background color over `raw`.
    pub(crate) const fn sidebar_bg(self, raw: &KodeThemeTokens) -> Color {
        match self.sidebar_bg {
            Some(color) => color,
            None => raw.chrome,
        }
    }

    /// Resolves the bottom/secondary panel background color over `raw`.
    pub(crate) const fn panel_bg(self, raw: &KodeThemeTokens) -> Color {
        match self.panel_bg {
            Some(color) => color,
            None => raw.card,
        }
    }

    /// Resolves the editor background color over `raw`.
    pub(crate) const fn editor_bg(self, raw: &KodeThemeTokens) -> Color {
        match self.editor_bg {
            Some(color) => color,
            None => raw.card,
        }
    }

    /// Resolves the accent hover color over `raw`.
    pub(crate) const fn accent_hover(self, raw: &KodeThemeTokens) -> Color {
        match self.accent_hover {
            Some(color) => color,
            None => compat_accent_tints(*raw).accent_hover,
        }
    }
}
