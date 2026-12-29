// @author kongweiguang
#![deny(unsafe_code)]

//! Settings 5-tier provenance badges (`SG-01`), per-key reset (`SG-02`), and JSONC validation (`EX-H01`).

use std::collections::BTreeMap;

use kode_core::i18n::ArgValue;
use kode_core::workbench::config::sync_validation::{
    default_setting_value, resolve_setting_with_badge, validate_settings_jsonc,
};
use kode_core::workbench::config::tiers::ConfigTier5;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::common::RenderContext;
use super::schema::setting_row_matches;
use super::widgets::h3_action;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::settings_h3::SettingsH3Action;

/// Ordered table of JSONC setting keys addressable via `SettingsH3Action::ResetSettingKey`.
pub(crate) const RESETTABLE_SETTING_KEYS: &[&str] = &[
    "workbench.theme",
    "workbench.followSystemTheme",
    "workbench.density",
    "workbench.iconTheme",
    "render.backend",
    "editor.fontSize",
    "editor.fontLigatures",
    "editor.fontFamily",
    "editor.tabSize",
    "editor.wordWrap",
    "editor.lineNumbers",
    "files.autoSave",
    "terminal.shell",
    "terminal.confirmClose",
];

/// Returns the compact numeric code for a resettable setting key.
#[must_use]
pub(crate) fn resettable_key_code(key: &str) -> Option<u8> {
    RESETTABLE_SETTING_KEYS
        .iter()
        .position(|&candidate| candidate == key)
        .and_then(|idx| u8::try_from(idx).ok())
}

/// Resolves a numeric reset code back to its canonical dot-delimited JSONC key.
#[must_use]
pub(crate) fn resettable_key_by_code(code: u8) -> Option<&'static str> {
    RESETTABLE_SETTING_KEYS.get(code as usize).copied()
}

/// Localized label for one of the 5 configuration provenance tiers.
#[must_use]
pub(crate) fn tier_label(tier: ConfigTier5) -> String {
    tr(match tier {
        ConfigTier5::Default => "settings-tier-default",
        ConfigTier5::Global => "settings-tier-global",
        ConfigTier5::Profile => "settings-tier-profile",
        ConfigTier5::Workspace => "settings-tier-workspace",
        ConfigTier5::Session => "settings-tier-session",
    })
}

/// Resolves the effective winning tier and whether `jsonc_key` carries an explicit override.
#[must_use]
pub(crate) fn resolve_key_provenance(jsonc_source: &str, jsonc_key: &str) -> (ConfigTier5, bool) {
    let (global_map, _) = validate_settings_jsonc(jsonc_source);
    let mut default_map = BTreeMap::new();
    if let Some(default_val) = default_setting_value(jsonc_key) {
        default_map.insert(jsonc_key.to_owned(), default_val);
    }
    let has_global = global_map.contains_key(jsonc_key);
    let resolved = resolve_setting_with_badge(
        &[
            (ConfigTier5::Default, default_map),
            (ConfigTier5::Global, global_map),
        ],
        jsonc_key,
    );
    match resolved {
        Some((val, _badge)) => (val.origin, has_global && val.origin != ConfigTier5::Default),
        None => (ConfigTier5::Default, has_global),
    }
}

/// Emits an inline JSONC validation error banner (`EX-H01`) when syntax or schema checks fail.
pub(super) fn emit_jsonc_validation_banner(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let (_, errors) = validate_settings_jsonc(&context.shell.settings.jsonc_source);
    let Some(first) = errors.first() else {
        return;
    };
    let banner = tr_args(
        "settings-validation-banner",
        &[
            ("count", ArgValue::Int(errors.len() as i64)),
            ("key", ArgValue::Str(&first.key)),
            ("msg", ArgValue::Str(&first.message)),
        ],
    );
    writer.container(node, context.styles.shell.settings.setting_row, |w| {
        w.container(
            node.child(1),
            context.styles.shell.settings.header_group,
            |w| {
                w.text_static(node.child(2), context.styles.text.error, "!");
                w.text_styled(node.child(3), context.styles.text.error, &banner);
            },
        );
    });
}

/// Display and provenance metadata for one Settings row.
pub(super) struct SettingRowMeta<'a> {
    pub(super) title: &'a str,
    pub(super) description: &'a str,
    pub(super) jsonc_key: &'a str,
}

/// Emits a setting row enhanced with its 5-tier provenance badge and per-key Reset button.
pub(super) fn setting_row_with_meta(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    meta: SettingRowMeta<'_>,
    control: impl FnOnce(&mut SlotWriter),
) {
    let SettingRowMeta {
        title,
        description,
        jsonc_key,
    } = meta;
    let (tier, overridden) =
        resolve_key_provenance(&context.shell.settings.jsonc_source, jsonc_key);
    let query = if context.shell.settings.font_size_editing {
        ""
    } else {
        context.shell.settings.search_query.as_str()
    };
    let row_style = if setting_row_matches(query, title, description, jsonc_key) {
        context.styles.shell.settings.setting_row_highlighted
    } else {
        context.styles.shell.settings.setting_row
    };
    writer.container(node, row_style, |writer| {
        writer.container(
            node.child(1),
            context.styles.shell.settings.setting_text_col,
            |writer| {
                writer.container(
                    node.child(2),
                    context.styles.shell.settings.title_badge_group,
                    |writer| {
                        writer.text_styled(node.child(3), context.styles.text.body, title);
                        let badge_label = tier_label(tier);
                        let (pill_style, badge_text_style) = if tier == ConfigTier5::Default {
                            (
                                context.styles.shell.settings.provenance_badge,
                                context.styles.text.dim,
                            )
                        } else {
                            (
                                context.styles.shell.settings.provenance_badge_override,
                                context.styles.text.accent,
                            )
                        };
                        writer.container(node.child(6), pill_style, |writer| {
                            writer.text_styled(
                                node.child(6).child(1),
                                badge_text_style,
                                &badge_label,
                            );
                        });
                        if overridden && let Some(code) = resettable_key_code(jsonc_key) {
                            let reset_lbl = tr("settings-reset-key");
                            let a11y_lbl = tr_args(
                                "settings-reset-key-a11y",
                                &[("key", ArgValue::Str(jsonc_key))],
                            );
                            let btn = node.child(7);
                            writer.begin_container(btn, context.styles.shell.settings.action_btn);
                            writer.on_click(h3_action(
                                context,
                                SettingsH3Action::ResetSettingKey(code),
                            ));
                            writer.a11y(SemanticRole::Button, &a11y_lbl);
                            writer.text_styled(btn.child(1), context.styles.text.muted, &reset_lbl);
                            writer.end();
                        }
                    },
                );
                writer.text_styled(
                    node.child(5),
                    context.styles.shell.settings.setting_desc,
                    description,
                );
            },
        );
        control(writer);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provenance_tracks_default_vs_global_and_validation_flags_bad_schema() {
        let valid = "{\n  \"editor.fontSize\": 18\n}\n";
        let (tier_font, overridden_font) = resolve_key_provenance(valid, "editor.fontSize");
        assert_eq!(tier_font, ConfigTier5::Global);
        assert!(overridden_font);

        let (tier_wrap, overridden_wrap) = resolve_key_provenance(valid, "editor.wordWrap");
        assert_eq!(tier_wrap, ConfigTier5::Default);
        assert!(!overridden_wrap);

        let invalid = "{\n  \"editor.fontSize\": 999,\n  \"files.autoSave\": \"yes\"\n}\n";
        let (_, errors) = validate_settings_jsonc(invalid);
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].key, "editor.fontSize");
        assert_eq!(errors[1].key, "files.autoSave");
    }

    #[test]
    fn resettable_key_round_trips_every_entry() {
        for (idx, &key) in RESETTABLE_SETTING_KEYS.iter().enumerate() {
            assert_eq!(resettable_key_code(key), Some(idx as u8));
            assert_eq!(resettable_key_by_code(idx as u8), Some(key));
        }
    }
}
