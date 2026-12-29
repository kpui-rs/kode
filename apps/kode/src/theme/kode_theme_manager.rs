// @author kongweiguang
#![deny(unsafe_code)]

//! Runtime `ThemeManager` holding the active `Arc<KodePalette>` and monotonic revision.

use std::sync::Arc;

use super::kode_theme_family::KodeThemeFamily;
use super::kode_themes::{KodePalette, KodeThemeId};

/// Holds the active `Arc<KodePalette>` and monotonic revision for paint-only theme swaps.
#[derive(Clone, Debug)]
pub(crate) struct ThemeManager {
    active: Arc<KodePalette>,
    revision: u64,
    last_warning: Option<String>,
}

impl Default for ThemeManager {
    fn default() -> Self {
        Self::new(KodeThemeId::KodeDark)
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
        self.select_builtin(KodeThemeFamily::Kode.resolve(os_dark));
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
