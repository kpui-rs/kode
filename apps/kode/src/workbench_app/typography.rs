// @author kongweiguang
#![deny(unsafe_code)]

//! Process-wide active [`EditorTypography`] shared by style registration, live hot-swap, and
//! width metrics.
//!
//! `chrome::ThemeStyleSets` pre-registers `EditorFontTier` tables for every built-in preset
//! family so switching `editor.fontFamily` (including live preview and Cancel rollback) swaps
//! rendered syntax and gutter styles immediately with zero restart required.

use std::sync::{Mutex, OnceLock};

use kode_core::workbench::{
    DEFAULT_CODE_FAMILY, EditorFontConfig, EditorTypography, MONO_FONT_PRESETS, ResolvedFontFamily,
};

#[cfg(not(test))]
/// Returns the process-wide typography slot, defaulting to the bundled family at 14px/22px.
fn slot() -> &'static Mutex<EditorTypography> {
    static SLOT: OnceLock<Mutex<EditorTypography>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(EditorTypography::default()))
}

#[cfg(test)]
thread_local! {
    /// Isolates active typography per test thread so parallel `fixture.rs` setups cannot race.
    static TEST_SLOT: std::cell::RefCell<EditorTypography> =
        std::cell::RefCell::new(EditorTypography::default());
}

/// Installs the active typography and bumps generation when family or size changes.
pub(crate) fn install(typography: EditorTypography) {
    #[cfg(not(test))]
    if let Ok(mut guard) = slot().lock() {
        *guard = typography;
    }
    #[cfg(test)]
    TEST_SLOT.with(|cell| *cell.borrow_mut() = typography);
}

/// Installs typography reconstructed from a persisted or live-previewed font config.
pub(crate) fn install_from_config(font: &EditorFontConfig, size_px: u8) {
    install(EditorTypography::from_config(font, 100).with_size(size_px));
}

/// Hot-swaps only the active font family while keeping the current size and generation chain.
pub(crate) fn install_family(family: &str) {
    let trimmed = family.trim();
    if trimmed.is_empty() {
        return;
    }
    #[cfg(not(test))]
    if let Ok(mut guard) = slot().lock() {
        let next = guard.clone().with_family(trimmed);
        *guard = next;
    }
    #[cfg(test)]
    TEST_SLOT.with(|cell| {
        let next = cell.borrow().clone().with_family(trimmed);
        *cell.borrow_mut() = next;
    });
}

/// Returns a clone of the currently active typography snapshot.
pub(crate) fn current() -> EditorTypography {
    #[cfg(not(test))]
    {
        slot().lock().map(|guard| guard.clone()).unwrap_or_default()
    }
    #[cfg(test)]
    {
        TEST_SLOT.with(|cell| cell.borrow().clone())
    }
}

/// Returns the resolved family details (configured vs actual rendered/fallback family).
pub(crate) fn resolved_family_info(family: &str) -> ResolvedFontFamily {
    let config = EditorFontConfig {
        family: family.to_owned(),
        ..EditorFontConfig::default()
    };
    EditorTypography::from_config(&config, 100).resolved_family(is_family_installed)
}

/// Returns the family the renderer will actually use, resolving a missing configured family to
/// the bundled family while leaving the user's original string preserved in settings.
pub(crate) fn resolved_code_font_family() -> String {
    current()
        .resolved_family(is_family_installed)
        .resolved()
        .to_owned()
}

/// Returns the pre-registered preset index for `family`, defaulting to `0` (`JetBrains Mono`).
#[must_use]
pub(crate) fn preset_family_index(family: &str) -> usize {
    MONO_FONT_PRESETS
        .iter()
        .position(|preset| preset.eq_ignore_ascii_case(family.trim()))
        .unwrap_or(0)
}

/// Returns the effective code-font family spec consumed by paint builders.
pub(crate) fn code_font_family_spec() -> kpui::types::FontFamily {
    family_spec_for(&resolved_code_font_family())
}

/// Converts a concrete font family name into a KPUI `FontFamily` descriptor.
pub(crate) fn family_spec_for(family: &str) -> kpui::types::FontFamily {
    let trimmed = family.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("monospace") {
        kpui::types::FontFamily::Mono
    } else {
        kpui::types::FontFamily::named(trimmed)
    }
}

/// Checks whether `family` is bundled or actually installed on the host OS.
///
/// On Windows, compares a DirectWrite probe glyph's `RunFontBinding` against a guaranteed-missing
/// sentinel family so typos and uninstalled custom families accurately report fallback to
/// [`DEFAULT_CODE_FAMILY`].
pub(crate) fn is_family_installed(family: &str) -> bool {
    let trimmed = family.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.eq_ignore_ascii_case(DEFAULT_CODE_FAMILY)
        || MONO_FONT_PRESETS
            .iter()
            .any(|preset| preset.eq_ignore_ascii_case(trimmed))
    {
        return true;
    }
    probe_os_font_installed(trimmed)
}

#[cfg(windows)]
fn probe_os_font_installed(family: &str) -> bool {
    use kpui::text::{ParagraphRequest, TextBackend, TextSpanStyle};
    use kpui::types::Px;

    type GlyphSig = Vec<(u32, u32)>;

    struct FontProbe {
        backend: kpui::text_windows::DirectWriteBackend,
        ui_sig: Option<GlyphSig>,
        mono_sig: Option<GlyphSig>,
    }

    let shape_sig = |backend: &kpui::text_windows::DirectWriteBackend, name: &str| -> Option<GlyphSig> {
        let req = ParagraphRequest::new("Mi0Wg", TextSpanStyle::new(Px(14.0)))
            .with_font_family(name);
        let layout = backend.layout_paragraph(&req).ok()?;
        let sig: GlyphSig = layout
            .runs()
            .iter()
            .flat_map(|run| run.glyphs().iter().map(|g| (g.glyph_id, g.advance.0.to_bits())))
            .collect();
        (!sig.is_empty()).then_some(sig)
    };

    static PROBE: OnceLock<Option<FontProbe>> = OnceLock::new();
    let probe = PROBE.get_or_init(|| {
        let fonts = crate::font_bundle::application_fonts();
        let (backend, _) =
            kpui::text_windows::DirectWriteBackend::try_new_with_fonts_lenient(&fonts).ok()?;
        // Compare actual shaped `(glyph_id, advance)` signatures rather than `RunFontBinding`
        // (whose resource hash includes the requested name). Both sentinels are required because
        // `kpui_text_windows` routes unknown names containing "mono" through `MONO_FALLBACK_CHAIN`.
        let ui_sig = shape_sig(&backend, "__KodeMissingSentinelFont_9F3A__");
        let mono_sig = shape_sig(&backend, "__KodeMissingSentinelMono_9F3A__");
        Some(FontProbe {
            backend,
            ui_sig,
            mono_sig,
        })
    });
    let Some(probe) = probe.as_ref() else {
        return false;
    };
    let Some(candidate) = shape_sig(&probe.backend, family) else {
        return false;
    };
    if probe.ui_sig.as_ref().is_some_and(|sent| *sent == candidate)
        || probe.mono_sig.as_ref().is_some_and(|sent| *sent == candidate)
    {
        return false;
    }
    true
}

#[cfg(not(windows))]
fn probe_os_font_installed(_family: &str) -> bool {
    false
}

/// Process-local lock serializing unit tests that mutate the active typography slot.
#[cfg(test)]
pub(crate) fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_family_is_reported_and_presets_stay_available() {
        let _guard = test_lock();
        install(EditorTypography::new("Consolas"));
        assert_eq!(resolved_code_font_family(), "Consolas");
        assert_eq!(preset_family_index("Consolas"), 2);
        install(EditorTypography::new("Missing Family XYZ 98765"));
        assert_eq!(resolved_code_font_family(), DEFAULT_CODE_FAMILY);
        let info = resolved_family_info("Missing Family XYZ 98765");
        assert!(info.is_fallback());
        assert_eq!(info.resolved(), DEFAULT_CODE_FAMILY);
        install(EditorTypography::default());
        assert_eq!(resolved_code_font_family(), "JetBrains Mono");
    }

    #[cfg(windows)]
    #[test]
    fn directwrite_probe_distinguishes_installed_vs_missing_custom_font() {
        assert!(!is_family_installed("Totally Nonexistent Font 42Z"));
        assert!(is_family_installed("Courier New"));
    }
}
