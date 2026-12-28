// @author kongweiguang
#![deny(unsafe_code)]

//! Bundled application fonts compiled into the binary and reused across render backends.
//!
//! The four static faces of the bundled `JetBrains Mono` typeface are embedded with `include_bytes!` so the editor
//! renders a consistent code typeface on machines where the family is not installed. The payload
//! is turned into [`kpui::ApplicationFont`] descriptors once and handed both to the native text
//! backend and to the width-measurement backend so glyph rendering and metrics stay identical.

use std::sync::{Arc, OnceLock};

/// Family name of the bundled code font.
pub(crate) const BUNDLED_CODE_FAMILY: &str = "JetBrains Mono";

static REGULAR: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/fonts/JetBrainsMono-Regular.ttf"
));
static BOLD: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/fonts/JetBrainsMono-Bold.ttf"
));
static ITALIC: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/fonts/JetBrainsMono-Italic.ttf"
));
static BOLD_ITALIC: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/fonts/JetBrainsMono-BoldItalic.ttf"
));

/// Returns the bundled font families as application-font descriptors.
///
/// Result is cached and cheap to clone: the underlying face payloads are shared `Arc<[u8]>`.
pub(crate) fn application_fonts() -> Vec<kpui::ApplicationFont> {
    static FONTS: OnceLock<Vec<kpui::ApplicationFont>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            vec![kpui::ApplicationFont::new(
                BUNDLED_CODE_FAMILY,
                vec![
                    Arc::<[u8]>::from(REGULAR),
                    Arc::<[u8]>::from(BOLD),
                    Arc::<[u8]>::from(ITALIC),
                    Arc::<[u8]>::from(BOLD_ITALIC),
                ],
            )]
        })
        .clone()
}

/// Returns the total bundled font payload size in bytes (regular + bold + italic + bold-italic).
#[cfg(test)]
#[must_use]
pub(crate) fn bundled_payload_bytes() -> usize {
    REGULAR.len() + BOLD.len() + ITALIC.len() + BOLD_ITALIC.len()
}

/// Creates the native Windows runtime host with the bundled application fonts registered.
///
/// Keeps the window-creation, font-load and diagnostic-fallback sequence in one place so the
/// native startup path in `fixture.rs` only needs a single call.
#[cfg(target_os = "windows")]
pub(crate) fn create_windows_host(
    descriptor: kpui::prelude::WindowConfig,
    preference: kpui::host::RenderBackendPreference,
) -> Result<kpui::host::windows::WindowsRuntimeHost, String> {
    let fonts = application_fonts();
    let (host, font_errors) = kpui::host::windows::WindowsRuntimeHost::new_with_backend_and_fonts(
        descriptor, preference, &fonts,
    )
    .map_err(|error| format!("native KPUI window creation failed: {error}"))?; // I18N-ALLOW: startup host diagnostic
    report_font_errors(&font_errors);
    Ok(host)
}

/// Emits a startup diagnostic for every rejected bundled font face; the host keeps running with
/// the system fallback chain so a corrupt payload degrades gracefully instead of aborting.
#[cfg(target_os = "windows")]
fn report_font_errors(errors: &[kpui::ApplicationFontLoadError]) {
    if errors.is_empty() {
        return;
    }
    #[allow(
        clippy::print_stderr,
        reason = "Startup diagnostic for rejected bundled font faces"
    )]
    {
        for error in errors {
            eprintln!("[kode-font] {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_faces_are_present_and_parse_as_truetype() {
        let fonts = application_fonts();
        assert_eq!(fonts.len(), 1);
        let font = &fonts[0];
        assert_eq!(font.family(), "JetBrains Mono");
        assert_eq!(font.faces().len(), 4);
        for face in font.faces() {
            // Every TrueType face begins with the 0x00010000 or "true"/"OTTO" sfnt version.
            assert!(
                face.len() > 1000,
                "face unexpectedly small: {} bytes",
                face.len()
            );
            let tag = &face[..4];
            let valid = tag == [0x00, 0x01, 0x00, 0x00]
                || tag == *b"true"
                || tag == *b"OTTO"
                || tag == *b"ttcf";
            assert!(valid, "unexpected sfnt header: {tag:?}");
        }
        assert!(bundled_payload_bytes() > 1_000_000);
    }
}
