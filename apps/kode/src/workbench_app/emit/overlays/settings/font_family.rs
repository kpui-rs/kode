// @author kongweiguang
#![deny(unsafe_code)]

//! Editor font-family dropdown selector with an explicit resolved/fallback label.
//!
//! `editor.fontFamily` is persisted verbatim, but the renderer can only resolve families that
//! are actually installed. This row uses a compact dropdown for preset and custom selection and
//! shows the family the renderer will use, so a missing family never silently masquerades as
//! active.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::RenderContext;
use super::dropdown::{SettingsDropdownId, emit_trigger};
use super::provenance::{SettingRowMeta, setting_row_with_meta};
use crate::workbench_app::i18n::tr;
use kode_core::workbench::{
    DEFAULT_CODE_FAMILY, EditorFontConfig, EditorTypography, MONO_FONT_PRESETS,
};

/// Resolves the family the renderer will actually use for a configured family string.
fn resolve(family: &str) -> kode_core::workbench::ResolvedFontFamily {
    let config = EditorFontConfig {
        family: family.to_owned(),
        ..EditorFontConfig::default()
    };
    EditorTypography::from_config(&config, 100).resolved_family(|candidate| {
        candidate.eq_ignore_ascii_case(DEFAULT_CODE_FAMILY)
            || MONO_FONT_PRESETS
                .iter()
                .any(|preset| preset.eq_ignore_ascii_case(candidate))
    })
}

/// Emits the localized Font Family row: IDEA dropdown plus a resolved / fallback caption.
pub(super) fn emit_font_family_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let settings = context.shell.settings.settings_view();
    let font = &settings.v5.font_config;
    let title = tr("settings-font-family-title");
    let description = tr("settings-font-family-desc");
    setting_row_with_meta(
        writer,
        context,
        node,
        SettingRowMeta {
            title: &title,
            description: &description,
            jsonc_key: "editor.fontFamily",
        },
        |writer| {
            let col = node.child(10);
            writer.container(col, context.styles.shell.settings.grid_col, |writer| {
                let current = if font.is_builtin_family() {
                    font.family.clone()
                } else {
                    tr("common-settings-custom")
                };
                emit_trigger(
                    writer,
                    context,
                    col.child(1),
                    SettingsDropdownId::EditorFontFamily,
                    &current,
                    &title,
                );
                let resolved = resolve(font.family.as_str());
                let caption = if resolved.is_fallback() {
                    format!("{} \u{2192} {}", resolved.configured(), resolved.resolved())
                } else {
                    resolved.resolved().to_owned()
                };
                let caption_style = if resolved.is_fallback() {
                    context.styles.text.warn
                } else {
                    context.styles.text.dim
                };
                writer.text_styled(node.child(15), caption_style, &caption);
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_family_reports_presets_and_missing_custom_fallback() {
        let preset = resolve(MONO_FONT_PRESETS[2]);
        assert!(!preset.is_fallback());
        assert_eq!(preset.resolved(), MONO_FONT_PRESETS[2]);
        let missing = resolve("Missing Custom Mono");
        assert!(missing.is_fallback());
        assert_eq!(missing.configured(), "Missing Custom Mono");
        assert_eq!(missing.resolved(), DEFAULT_CODE_FAMILY);
    }
}
