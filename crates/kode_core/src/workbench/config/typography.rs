// @author kongweiguang
#![deny(unsafe_code)]

//! Single authoritative editor-typography snapshot shared by every code surface.
//!
//! The editor, diff view, terminal, code preview, and `font_metrics` measurement all read the
//! family, size, line height, ligature, and zoom from one [`EditorTypography`] value instead of
//! hard-coding `FontFamily::Mono`. Every mutation bumps [`EditorTypography::generation`] so style
//! re-resolution, width re-measurement, and stale-glyph invalidation can be funnelled through one
//! change signal instead of scattered ad-hoc invalidation.

use super::schema_16::{
    DEFAULT_EDITOR_FONT_SIZE_PX, DEFAULT_EDITOR_LINE_HEIGHT_PX, EditorFontConfig, FONT_SIZE_MAX_PX,
    FONT_SIZE_MIN_PX, MONO_FONT_PRESETS, line_height_for_size,
};

/// Bundled family identity used as the guaranteed fallback when a configured family is missing.
///
/// Kode always ships this family via `ApplicationFont`, so the reported fallback is a real family
/// the renderer can actually resolve rather than an opaque system default.
pub const DEFAULT_CODE_FAMILY: &str = MONO_FONT_PRESETS[0];

/// Minimum accepted editor zoom percentage.
pub const ZOOM_MIN_PCT: u16 = 75;
/// Maximum accepted editor zoom percentage.
pub const ZOOM_MAX_PCT: u16 = 200;

/// Immutable typography snapshot consumed by every code surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorTypography {
    family: String,
    size_px: u8,
    line_height_px: u8,
    ligatures: bool,
    zoom_pct: u16,
    generation: u64,
}

impl Default for EditorTypography {
    fn default() -> Self {
        Self::new(DEFAULT_CODE_FAMILY)
    }
}

impl EditorTypography {
    /// Creates typography from a configured font family name and the default size/line-height.
    #[must_use]
    pub fn new(family: impl Into<String>) -> Self {
        let family = normalize_family(family.into());
        Self {
            family,
            size_px: DEFAULT_EDITOR_FONT_SIZE_PX,
            line_height_px: DEFAULT_EDITOR_LINE_HEIGHT_PX,
            ligatures: true,
            zoom_pct: 100,
            generation: 0,
        }
    }

    /// Reconstructs the snapshot from a persisted [`EditorFontConfig`] and a zoom percentage.
    #[must_use]
    pub fn from_config(config: &EditorFontConfig, zoom_pct: u16) -> Self {
        let size_px = config.size_px.clamp(FONT_SIZE_MIN_PX, FONT_SIZE_MAX_PX);
        Self {
            family: normalize_family(config.family.clone()),
            size_px,
            line_height_px: line_height_for_size(size_px),
            ligatures: config.ligatures,
            zoom_pct: clamp_zoom(zoom_pct),
            generation: 0,
        }
    }

    /// Returns the configured (possibly user-custom) family name.
    #[must_use]
    pub fn family(&self) -> &str {
        &self.family
    }

    /// Returns the editor font size in logical pixels.
    #[must_use]
    pub const fn size_px(&self) -> u8 {
        self.size_px
    }

    /// Returns the resolved integer line height in logical pixels.
    #[must_use]
    pub const fn line_height_px(&self) -> u8 {
        self.line_height_px
    }

    /// Returns whether ligatures are enabled.
    #[must_use]
    pub const fn ligatures(&self) -> bool {
        self.ligatures
    }

    /// Returns the editor zoom percentage (`100` = 1.0x).
    #[must_use]
    pub const fn zoom_pct(&self) -> u16 {
        self.zoom_pct
    }

    /// Returns the editor zoom as a floating scale factor (`1.0` at 100%).
    #[must_use]
    pub fn scale(&self) -> f32 {
        f32::from(self.zoom_pct) / 100.0
    }

    /// Returns the monotonic generation bumped on every typography change.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Replaces the family, trimming blanks and bumping the generation when it changes.
    #[must_use]
    pub fn with_family(mut self, family: impl Into<String>) -> Self {
        let next = normalize_family(family.into());
        if next != self.family {
            self.family = next;
            self.bump();
        }
        self
    }

    /// Sets the font size, re-deriving the line height and bumping the generation when it changes.
    #[must_use]
    pub fn with_size(mut self, size_px: u8) -> Self {
        let clamped = size_px.clamp(FONT_SIZE_MIN_PX, FONT_SIZE_MAX_PX);
        if clamped != self.size_px {
            self.size_px = clamped;
            self.line_height_px = line_height_for_size(clamped);
            self.bump();
        }
        self
    }

    /// Toggles ligatures, bumping the generation only when the flag changes.
    #[must_use]
    pub fn with_ligatures(mut self, ligatures: bool) -> Self {
        if ligatures != self.ligatures {
            self.ligatures = ligatures;
            self.bump();
        }
        self
    }

    /// Sets the zoom percentage, clamped to `75..=200` and bumped when it changes.
    #[must_use]
    pub fn with_zoom(mut self, zoom_pct: u16) -> Self {
        let clamped = clamp_zoom(zoom_pct);
        if clamped != self.zoom_pct {
            self.zoom_pct = clamped;
            self.bump();
        }
        self
    }

    /// Returns a fresh snapshot restored to factory defaults while preserving the current zoom.
    #[must_use]
    pub fn reset_to_default(&self) -> Self {
        let mut reset = Self::from_config(&EditorFontConfig::default(), self.zoom_pct);
        reset.generation = self.generation.saturating_add(1);
        reset
    }

    /// Resolves the configured family against the set of actually-available families.
    ///
    /// The configured string is always preserved verbatim so the UI can show what the user chose;
    /// when the family is missing, `resolved` reports the bundled family the renderer will use.
    #[must_use]
    pub fn resolved_family<F>(&self, is_available: F) -> ResolvedFontFamily
    where
        F: Fn(&str) -> bool,
    {
        let configured = self.family.trim().to_owned();
        if !configured.is_empty() && is_available(&configured) {
            ResolvedFontFamily {
                resolved: configured.clone(),
                configured,
                is_fallback: false,
            }
        } else {
            ResolvedFontFamily {
                resolved: DEFAULT_CODE_FAMILY.to_owned(),
                configured,
                is_fallback: true,
            }
        }
    }

    /// Advances the generation counter without changing any typography field.
    fn bump(&mut self) {
        self.generation = self.generation.saturating_add(1);
    }
}

/// Outcome of resolving a configured family against available families.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedFontFamily {
    configured: String,
    resolved: String,
    is_fallback: bool,
}

impl ResolvedFontFamily {
    /// Returns the user's original configured family string.
    #[must_use]
    pub fn configured(&self) -> &str {
        &self.configured
    }

    /// Returns the family the renderer will actually use.
    #[must_use]
    pub fn resolved(&self) -> &str {
        &self.resolved
    }

    /// Returns whether resolution fell back to the bundled family.
    #[must_use]
    pub const fn is_fallback(&self) -> bool {
        self.is_fallback
    }
}

/// Trims a family name and substitutes the bundled family when the result is empty.
fn normalize_family(family: String) -> String {
    let trimmed = family.trim();
    if trimmed.is_empty() {
        DEFAULT_CODE_FAMILY.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Clamps a zoom percentage into the supported `75..=200` range.
const fn clamp_zoom(zoom_pct: u16) -> u16 {
    if zoom_pct < ZOOM_MIN_PCT {
        ZOOM_MIN_PCT
    } else if zoom_pct > ZOOM_MAX_PCT {
        ZOOM_MAX_PCT
    } else {
        zoom_pct
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_typography_matches_new_defaults() {
        let typo = EditorTypography::default();
        assert_eq!(typo.family(), "JetBrains Mono");
        assert_eq!(typo.size_px(), 14);
        assert_eq!(typo.line_height_px(), 22);
        assert!(typo.ligatures());
        assert_eq!(typo.zoom_pct(), 100);
        assert_eq!(typo.generation(), 0);
        assert!((typo.scale() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn switching_families_bumps_generation_and_keeps_identity() {
        let typo = EditorTypography::default();
        let cascadia = typo.with_family("Cascadia Mono");
        assert_eq!(cascadia.family(), "Cascadia Mono");
        assert_eq!(cascadia.generation(), 1);
        let consolas = cascadia.with_family("Consolas");
        assert_eq!(consolas.family(), "Consolas");
        assert_eq!(consolas.generation(), 2);
        // Re-selecting the same family must not churn the generation.
        assert_eq!(consolas.with_family("Consolas").generation(), 2);
    }

    #[test]
    fn size_changes_recompute_line_height_and_bump_generation() {
        let typo = EditorTypography::default().with_size(16);
        assert_eq!(typo.size_px(), 16);
        assert_eq!(typo.line_height_px(), 25);
        assert_eq!(typo.generation(), 1);
        let clamped = typo.with_size(200);
        assert_eq!(clamped.size_px(), FONT_SIZE_MAX_PX);
        assert_eq!(clamped.generation(), 2);
    }

    #[test]
    fn zoom_and_ligature_changes_bump_generation_only_when_effective() {
        let typo = EditorTypography::default();
        assert_eq!(typo.clone().with_ligatures(true).generation(), 0);
        assert_eq!(typo.clone().with_ligatures(false).generation(), 1);
        assert_eq!(typo.clone().with_zoom(150).generation(), 1);
        assert!((typo.with_zoom(150).scale() - 1.5).abs() < f32::EPSILON);
        assert_eq!(
            EditorTypography::default().with_zoom(500).zoom_pct(),
            ZOOM_MAX_PCT
        );
    }

    #[test]
    fn missing_custom_family_falls_back_while_preserving_configured_string() {
        let typo = EditorTypography::new("Nonexistent Custom Mono").with_size(16);
        let resolved = typo.resolved_family(|family| family.eq_ignore_ascii_case("JetBrains Mono"));
        assert_eq!(resolved.configured(), "Nonexistent Custom Mono");
        assert_eq!(resolved.resolved(), "JetBrains Mono");
        assert!(resolved.is_fallback());

        let present =
            typo.resolved_family(|family| family.eq_ignore_ascii_case("Nonexistent Custom Mono"));
        assert_eq!(present.configured(), "Nonexistent Custom Mono");
        assert_eq!(present.resolved(), "Nonexistent Custom Mono");
        assert!(!present.is_fallback());
    }

    #[test]
    fn reset_restores_defaults_and_preserves_zoom() {
        let typo = EditorTypography::new("Consolas")
            .with_size(20)
            .with_ligatures(false)
            .with_zoom(150);
        let reset = typo.reset_to_default();
        assert_eq!(reset.family(), "JetBrains Mono");
        assert_eq!(reset.size_px(), 14);
        assert_eq!(reset.line_height_px(), 22);
        assert!(reset.ligatures());
        assert_eq!(reset.zoom_pct(), 150);
        assert_eq!(reset.generation(), typo.generation() + 1);
    }

    #[test]
    fn blank_family_normalizes_to_bundled_default() {
        assert_eq!(EditorTypography::new("   ").family(), "JetBrains Mono");
    }
}
