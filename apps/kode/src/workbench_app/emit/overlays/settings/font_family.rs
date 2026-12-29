// @author kongweiguang
#![deny(unsafe_code)]

//! Editor font-family dropdown selector, editable Custom input, and live DirectWrite validation.
//!
//! `editor.fontFamily` is persisted verbatim, never overwritten with a literal `"Custom Mono"`.
//! Selecting `Custom` reveals an editable single-line input box validated against installed OS
//! fonts so a missing family explicitly displays its real fallback face.

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::common::RenderContext;
use super::dropdown::{SettingsDropdownId, emit_trigger};
use super::provenance::{SettingRowMeta, setting_row_with_meta};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::settings_h3::settings_draft::{
    self as draft_actions, is_custom_font_editing,
};
use crate::workbench_app::typography;
use kode_core::workbench::ResolvedFontFamily;

/// Resolves the family the renderer will actually use for a configured family string.
fn resolve(family: &str) -> ResolvedFontFamily {
    typography::resolved_family_info(family)
}

/// Emits the localized Font Family row: preset dropdown, optional Custom input, and fallback hint.
pub(super) fn emit_font_family_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let shell_settings = &context.shell.settings;
    let settings = shell_settings.settings_view();
    let font = &settings.v5.font_config;
    let editing_custom = is_custom_font_editing(shell_settings);
    let show_custom_input = editing_custom || !font.is_builtin_family();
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
            writer.container(col, context.styles.shell.settings.control_col, |writer| {
                let current = if show_custom_input {
                    tr("common-settings-custom")
                } else {
                    font.family.clone()
                };
                emit_trigger(
                    writer,
                    context,
                    col.child(1),
                    SettingsDropdownId::EditorFontFamily,
                    &current,
                    &title,
                );
                if show_custom_input {
                    emit_custom_font_input(writer, context, col.child(2), editing_custom, &title);
                    emit_resolved_caption(writer, context, node.child(15), editing_custom, &font.family);
                } else if resolve(&font.family).is_fallback() {
                    emit_resolved_caption(writer, context, node.child(15), false, &font.family);
                }
            });
        },
    );
}

/// Emits the editable single-line Custom font-family input directly below the dropdown.
fn emit_custom_font_input(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    field: NodeKey,
    editing_custom: bool,
    a11y_title: &str,
) {
    let shell_settings = &context.shell.settings;
    let field_style = if editing_custom {
        context.styles.shell.settings.search_box_active
    } else {
        context.styles.shell.settings.search_box
    };
    let displayed = if editing_custom {
        shell_settings.search_query.as_str()
    } else {
        shell_settings.settings_view().v5.font_config.family.as_str()
    };
    let ui_px = shell_settings.settings_view().v5.ui_font_size;
    let width_px = crate::workbench_app::chrome::tokens::ui_scale_metrics(ui_px).dropdown_width_px;
    writer.begin_container(field, field_style);
    if let Ok(ov) = kpui::prelude::LayoutOverride::new_checked(
        width_px,
        0.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W,
    ) {
        writer.set_layout_override(ov);
    }
    writer.on_click(super::route(context, draft_actions::FOCUS_CUSTOM_FONT));
    writer.a11y(SemanticRole::TextBox, a11y_title);
    writer.text_styled(
        field.child(1),
        if displayed.is_empty() {
            context.styles.text.dim
        } else {
            context.styles.text.body
        },
        if displayed.is_empty() {
            "Consolas"
        } else {
            displayed
        },
    );
    writer.end();
}

/// Emits the resolved font family or explicit `configured -> fallback` warning caption.
fn emit_resolved_caption(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    editing_custom: bool,
    configured_family: &str,
) {
    let probe_name = if editing_custom && !context.shell.settings.search_query.trim().is_empty() {
        context.shell.settings.search_query.trim()
    } else {
        configured_family
    };
    let resolved = resolve(probe_name);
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
    writer.text_styled(node, caption_style, &caption);
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::workbench::{DEFAULT_CODE_FAMILY, MONO_FONT_PRESETS};

    #[test]
    fn resolved_family_reports_presets_and_missing_custom_fallback() {
        let preset = resolve(MONO_FONT_PRESETS[2]);
        assert!(!preset.is_fallback());
        assert_eq!(preset.resolved(), MONO_FONT_PRESETS[2]);
        let missing = resolve("Missing Custom Mono 98765");
        assert!(
            missing.is_fallback(),
            "expected fallback for Missing Custom Mono 98765, got resolved={:?}",
            missing.resolved()
        );
        assert_eq!(missing.configured(), "Missing Custom Mono 98765");
        assert_eq!(missing.resolved(), DEFAULT_CODE_FAMILY);
    }
}
