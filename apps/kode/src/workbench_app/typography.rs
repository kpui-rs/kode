// @author kongweiguang
#![deny(unsafe_code)]

//! Process-wide active [`EditorTypography`] shared by style registration and width metrics.
//!
//! Style ids are interned once at application registration, then referenced every frame. The
//! active typography is therefore installed once at startup before `register` runs; every code
//! surface builder (`chrome::mono_paint`, `chrome::mono_container`, the editor surface container)
//! and the direct-width measurer (`font_metrics`) read the same family from here so glyph
//! rendering and measured advances can never diverge. A full in-session family hot-swap would
//! additionally require the kpui style registry to rebind interned styles; that path is documented
//! as a boundary because the registry is not mutable at runtime.

use std::sync::{Mutex, OnceLock};

use kode_core::workbench::{DEFAULT_CODE_FAMILY, EditorTypography, MONO_FONT_PRESETS};

/// Returns the process-wide typography slot, defaulting to the bundled family at 14px/22px.
fn slot() -> &'static Mutex<EditorTypography> {
    static SLOT: OnceLock<Mutex<EditorTypography>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(EditorTypography::default()))
}

/// Installs the active typography; call once at startup before styles are registered.
pub(crate) fn install(typography: EditorTypography) {
    if let Ok(mut guard) = slot().lock() {
        *guard = typography;
    }
}

/// Installs typography reconstructed from a persisted font config and effective editor size.
pub(crate) fn install_from_config(font: &kode_core::workbench::EditorFontConfig, size_px: u8) {
    install(EditorTypography::from_config(font, 100).with_size(size_px));
}

/// Returns a clone of the currently active typography snapshot.
pub(crate) fn current() -> EditorTypography {
    slot().lock().map(|guard| guard.clone()).unwrap_or_default()
}

/// Returns the family the renderer will actually use, resolving a missing configured family to
/// the bundled family while leaving the user's original string preserved in settings.
pub(crate) fn resolved_code_font_family() -> String {
    current()
        .resolved_family(family_is_available)
        .resolved()
        .to_owned()
}

/// Returns the effective code-font family spec consumed by paint builders.
pub(crate) fn code_font_family_spec() -> kpui::types::FontFamily {
    let family = resolved_code_font_family();
    if family.is_empty() || family.eq_ignore_ascii_case("monospace") {
        kpui::types::FontFamily::Mono
    } else {
        kpui::types::FontFamily::named(&family)
    }
}

/// Treats the bundled family and the built-in preset families as installed; everything else falls
/// back to the bundled code font so a typo in a custom family never yields an opaque system face.
fn family_is_available(family: &str) -> bool {
    family.eq_ignore_ascii_case(DEFAULT_CODE_FAMILY)
        || MONO_FONT_PRESETS
            .iter()
            .any(|preset| preset.eq_ignore_ascii_case(family))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_family_is_reported_and_presets_stay_available() {
        install(EditorTypography::new("Consolas"));
        assert_eq!(resolved_code_font_family(), "Consolas");
        install(EditorTypography::new("Missing Family XYZ"));
        assert_eq!(resolved_code_font_family(), DEFAULT_CODE_FAMILY);
        install(EditorTypography::default());
        assert_eq!(resolved_code_font_family(), "JetBrains Mono");
    }
}
