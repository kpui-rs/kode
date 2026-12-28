// @author kongweiguang
#![deny(unsafe_code)]

//! Editor font-family selector with an explicit resolved/fallback label.
//!
//! `editor.fontFamily` is persisted verbatim, but the renderer can only resolve families that
//! are actually installed. This row keeps the preset buttons (the real write path) and shows
//! the family the renderer will use, so a typo in a custom family can never silently masquerade
//! as an active font.

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::super::common::{RenderContext, text_button};
use super::provenance::{SettingRowMeta, setting_row_with_meta};
use super::widgets::h3_action;
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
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

/// Emits the `editor.fontFamily` row: preset pills plus a resolved / fallback caption.
pub(super) fn emit_font_family_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let settings = context.shell.settings.settings_view();
    let font = &settings.v5.font_config;
    setting_row_with_meta(
        writer,
        context,
        node,
        SettingRowMeta {
            title: "editor.fontFamily",
            description: &tr("settings-page-font-tabs"),
            jsonc_key: "editor.fontFamily",
        },
        |writer| {
            let grid = node.child(10);
            writer.container(grid, context.styles.shell.settings.grid_col, |writer| {
                for (row, start) in [(11_u64, 0_usize), (12, 3)].into_iter() {
                    let row_node = node.child(row);
                    writer.container(row_node, context.styles.shell.settings.grid_row, |writer| {
                        for (col, idx) in (start..(start + 3)).enumerate() {
                            emit_preset(
                                writer,
                                context,
                                row_node,
                                1 + col as u64,
                                idx,
                                font.family.as_str(),
                            );
                        }
                    });
                }
                let custom_row = node.child(14);
                writer.container(
                    custom_row,
                    context.styles.shell.settings.grid_row,
                    |writer| {
                        let active = !font.is_builtin_family();
                        text_button(
                            writer,
                            custom_row.child(1),
                            if active {
                                context.styles.shell.settings.compact_btn_active
                            } else {
                                context.styles.shell.settings.compact_btn
                            },
                            &tr("common-settings-custom"),
                            if active {
                                context.styles.text.white
                            } else {
                                context.styles.text.body
                            },
                            h3_action(context, SettingsH3Action::SetFontFamilyPreset(6)),
                        );
                    },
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

/// Emits one monospace preset pill at `idx` inside `row`.
fn emit_preset(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    child: u64,
    idx: usize,
    family: &str,
) {
    let Some(preset) = MONO_FONT_PRESETS.get(idx).copied() else {
        return;
    };
    let active = family.eq_ignore_ascii_case(preset);
    text_button(
        writer,
        row.child(child),
        if active {
            context.styles.shell.settings.compact_btn_active
        } else {
            context.styles.shell.settings.compact_btn
        },
        preset,
        if active {
            context.styles.text.white
        } else {
            context.styles.text.body
        },
        h3_action(context, SettingsH3Action::SetFontFamilyPreset(idx as u8)),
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
