// @author kongweiguang
#![deny(unsafe_code)]

//! Default workbench design tokens and the supported VS Code color-theme subset.

use std::collections::BTreeMap;
use std::fmt;

/// Baseline design tokens used before user or workspace theme overrides.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DesignTokens {
    activity_bar_width_px: u8,
    titlebar_height_px: u8,
    tab_bar_height_px: u8,
    status_bar_height_px: u8,
    tree_row_height_px: u8,
    ui_font_min_px: u8,
    ui_font_max_px: u8,
    editor_font_px: u8,
    editor_line_height_min: f32,
    editor_line_height_max: f32,
    spacing_px: [u8; 4],
    radius_min_px: u8,
    radius_max_px: u8,
    divider_physical_px: u8,
}

impl DesignTokens {
    /// Returns the baseline activity rail width in logical pixels.
    #[must_use]
    pub const fn activity_bar_width_px(self) -> u8 {
        self.activity_bar_width_px
    }

    /// Returns the baseline titlebar height in logical pixels.
    #[must_use]
    pub const fn titlebar_height_px(self) -> u8 {
        self.titlebar_height_px
    }

    /// Returns the baseline tab strip height in logical pixels.
    #[must_use]
    pub const fn tab_bar_height_px(self) -> u8 {
        self.tab_bar_height_px
    }

    /// Returns the baseline status bar height in logical pixels.
    #[must_use]
    pub const fn status_bar_height_px(self) -> u8 {
        self.status_bar_height_px
    }

    /// Returns the baseline resource tree row height in logical pixels.
    #[must_use]
    pub const fn tree_row_height_px(self) -> u8 {
        self.tree_row_height_px
    }

    /// Returns the minimum standard UI font size in logical pixels.
    #[must_use]
    pub const fn ui_font_min_px(self) -> u8 {
        self.ui_font_min_px
    }

    /// Returns the maximum standard UI font size in logical pixels.
    #[must_use]
    pub const fn ui_font_max_px(self) -> u8 {
        self.ui_font_max_px
    }

    /// Returns the default editor font size in logical pixels.
    #[must_use]
    pub const fn editor_font_px(self) -> u8 {
        self.editor_font_px
    }

    /// Returns the minimum editor line height multiplier.
    #[must_use]
    pub const fn editor_line_height_min(self) -> f32 {
        self.editor_line_height_min
    }

    /// Returns the maximum editor line height multiplier.
    #[must_use]
    pub const fn editor_line_height_max(self) -> f32 {
        self.editor_line_height_max
    }

    /// Returns the four baseline spacing values in logical pixels.
    #[must_use]
    pub const fn spacing_px(self) -> [u8; 4] {
        self.spacing_px
    }

    /// Returns the minimum control radius in logical pixels.
    #[must_use]
    pub const fn radius_min_px(self) -> u8 {
        self.radius_min_px
    }

    /// Returns the maximum control radius in logical pixels.
    #[must_use]
    pub const fn radius_max_px(self) -> u8 {
        self.radius_max_px
    }

    /// Returns the divider thickness in physical pixels.
    #[must_use]
    pub const fn divider_physical_px(self) -> u8 {
        self.divider_physical_px
    }
}

/// Frozen default tokens from the workbench visual contract.
pub const DEFAULT_DESIGN_TOKENS: DesignTokens = DesignTokens {
    activity_bar_width_px: 44,
    titlebar_height_px: 36,
    tab_bar_height_px: 34,
    status_bar_height_px: 24,
    tree_row_height_px: 24,
    ui_font_min_px: 13,
    ui_font_max_px: 14,
    editor_font_px: 14,
    editor_line_height_min: 1.45,
    editor_line_height_max: 1.60,
    spacing_px: [4, 8, 12, 16],
    radius_min_px: 4,
    radius_max_px: 6,
    divider_physical_px: 1,
};

/// One foreground and optional font style for a token scope.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TokenColorRule {
    scopes: Vec<String>,
    foreground: Option<String>,
    font_style: Option<String>,
}

impl TokenColorRule {
    /// Creates a validated token rule with one or more non-empty scopes.
    pub fn new(
        scopes: Vec<String>,
        foreground: Option<String>,
        font_style: Option<String>,
    ) -> Result<Self, ThemeError> {
        if scopes.is_empty() || scopes.iter().any(|scope| scope.trim().is_empty()) {
            return Err(ThemeError::InvalidTokenScope);
        }
        if foreground
            .as_deref()
            .is_some_and(|color| !valid_color(color))
        {
            return Err(ThemeError::InvalidColor);
        }
        Ok(Self {
            scopes,
            foreground,
            font_style,
        })
    }

    /// Returns the scopes affected by this rule.
    #[must_use]
    pub fn scopes(&self) -> &[String] {
        &self.scopes
    }

    /// Returns the foreground color, when specified.
    #[must_use]
    pub fn foreground(&self) -> Option<&str> {
        self.foreground.as_deref()
    }

    /// Returns the font style, when specified.
    #[must_use]
    pub fn font_style(&self) -> Option<&str> {
        self.font_style.as_deref()
    }
}

/// A bounded VS Code JSONC theme subset with UI and semantic token palettes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Theme {
    id: String,
    colors: BTreeMap<String, String>,
    token_colors: Vec<TokenColorRule>,
    semantic_token_colors: BTreeMap<String, String>,
}

impl Theme {
    /// Creates a validated theme; color values use `#RRGGBB` or `#RRGGBBAA` spelling.
    pub fn new(
        id: impl Into<String>,
        colors: BTreeMap<String, String>,
        token_colors: Vec<TokenColorRule>,
        semantic_token_colors: BTreeMap<String, String>,
    ) -> Result<Self, ThemeError> {
        let id = id.into();
        if id.is_empty() || id.len() > 128 {
            return Err(ThemeError::InvalidId);
        }
        if colors.len() > 512 || token_colors.len() > 256 || semantic_token_colors.len() > 256 {
            return Err(ThemeError::ThemeBudgetExceeded);
        }
        if colors.values().any(|color| !valid_color(color))
            || semantic_token_colors
                .values()
                .any(|color| !valid_color(color))
        {
            return Err(ThemeError::InvalidColor);
        }
        Ok(Self {
            id,
            colors,
            token_colors,
            semantic_token_colors,
        })
    }

    /// Returns the stable theme identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns UI color tokens in stable key order.
    #[must_use]
    pub fn colors(&self) -> &BTreeMap<String, String> {
        &self.colors
    }

    /// Returns text token rules in declared order.
    #[must_use]
    pub fn token_colors(&self) -> &[TokenColorRule] {
        &self.token_colors
    }

    /// Returns semantic token colors in stable key order.
    #[must_use]
    pub fn semantic_token_colors(&self) -> &BTreeMap<String, String> {
        &self.semantic_token_colors
    }

    /// Returns the built-in dark palette used by an empty workbench.
    #[must_use]
    pub fn default_dark() -> Self {
        let mut colors = BTreeMap::new();
        colors.insert("editor.background".to_owned(), "#1E1E1E".to_owned());
        colors.insert("editor.foreground".to_owned(), "#D4D4D4".to_owned());
        colors.insert("sideBar.background".to_owned(), "#252526".to_owned());
        colors.insert("statusBar.background".to_owned(), "#007ACC".to_owned());
        let token_colors = vec![TokenColorRule {
            scopes: vec!["comment".to_owned()],
            foreground: Some("#6A9955".to_owned()),
            font_style: Some("italic".to_owned()),
        }];
        let mut semantic = BTreeMap::new();
        semantic.insert("class".to_owned(), "#4EC9B0".to_owned());
        semantic.insert("function".to_owned(), "#DCDCAA".to_owned());
        Self {
            id: "kode.dark".to_owned(),
            colors,
            token_colors,
            semantic_token_colors: semantic,
        }
    }
}

/// Rejection from the supported theme schema or its explicit budgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThemeError {
    /// The theme identifier is empty or too long.
    InvalidId,
    /// A color is not a supported six or eight digit hex color.
    InvalidColor,
    /// A token rule has no non-empty scope.
    InvalidTokenScope,
    /// A theme contains too many colors or token rules.
    ThemeBudgetExceeded,
}

impl fmt::Display for ThemeError {
    /// Keeps theme schema failures free of user-provided color data.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid theme: {self:?}")
    }
}

impl std::error::Error for ThemeError {}

/// Checks color syntax before a theme can enter a published generation.
fn valid_color(color: &str) -> bool {
    matches!(color.len(), 7 | 9)
        && color.starts_with('#')
        && color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pins the visible geometry and typography defaults to the design contract.
    #[test]
    fn default_design_token_constants_are_exact() {
        assert_eq!(DEFAULT_DESIGN_TOKENS.activity_bar_width_px(), 44);
        assert_eq!(DEFAULT_DESIGN_TOKENS.titlebar_height_px(), 36);
        assert_eq!(DEFAULT_DESIGN_TOKENS.tab_bar_height_px(), 34);
        assert_eq!(DEFAULT_DESIGN_TOKENS.status_bar_height_px(), 24);
        assert_eq!(DEFAULT_DESIGN_TOKENS.tree_row_height_px(), 24);
        assert_eq!(
            (
                DEFAULT_DESIGN_TOKENS.ui_font_min_px(),
                DEFAULT_DESIGN_TOKENS.ui_font_max_px()
            ),
            (13, 14)
        );
        assert_eq!(DEFAULT_DESIGN_TOKENS.editor_font_px(), 14);
        assert_eq!(
            (
                DEFAULT_DESIGN_TOKENS.editor_line_height_min(),
                DEFAULT_DESIGN_TOKENS.editor_line_height_max()
            ),
            (1.45, 1.60)
        );
        assert_eq!(DEFAULT_DESIGN_TOKENS.spacing_px(), [4, 8, 12, 16]);
        assert_eq!(
            (
                DEFAULT_DESIGN_TOKENS.radius_min_px(),
                DEFAULT_DESIGN_TOKENS.radius_max_px()
            ),
            (4, 6)
        );
        assert_eq!(DEFAULT_DESIGN_TOKENS.divider_physical_px(), 1);
    }
}
