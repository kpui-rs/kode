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
    "editor.trimTrailingWhitespaceOnSave",
    "editor.insertFinalNewline",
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
        // Use the clipped `grow_min_zero()` text column instead of `FitContent` `header_group`
        // so `text.error`'s `WhiteSpace::Normal` wraps cleanly inside the right content pane.
        w.container(
            node.child(1),
            context.styles.shell.settings.setting_text_col,
            |w| {
                w.text_styled(
                    node.child(3),
                    context.styles.text.error,
                    &format!("! {banner}"),
                );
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

    fn overlay_rect(
        snapshot: &kpui::runtime::DerivedFrameSnapshot,
        kernel: &kpui::kernel::Kernel,
        scope: kpui::types::ScopeId,
        key: NodeKey,
        label: &str,
    ) -> kpui::types::Rect<kpui::types::DevicePx> {
        let slots = kernel.committed_scope_slots(scope).unwrap_or(&[]);
        let idx = slots
            .iter()
            .position(|s| s.key == key)
            .unwrap_or_else(|| panic!("missing slot for {label}"));
        let node_id = kernel
            .committed_scope_node_id(scope, idx)
            .unwrap_or_else(|| panic!("missing node id for {label}"));
        snapshot
            .snapped_bounds()
            .iter()
            .find(|(id, _)| *id == node_id)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("missing bounds for {label}"))
    }

    fn open_plugins_with_invalid_jsonc(
        dir: &std::path::Path,
        viewport: kpui::prelude::Size<kpui::prelude::Px>,
    ) -> crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost> {
        let settings_path = dir.join("settings.jsonc");
        std::fs::write(
            &settings_path,
            "{\n  \"plugins.enabled\": \"not-an-array-value-and-very-long-invalid-payload-for-wrap-check\"\n}\n",
        )
        .unwrap_or_else(|e| panic!("write: {e}"));
        let settings =
            crate::workbench_app::shell_state::SettingsState::load_from_file(&settings_path)
                .unwrap_or_else(|e| panic!("load: {e}"));
        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            settings,
            kpui::prelude::HeadlessHost::new(viewport),
            dir,
            kpui::prelude::WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime: {e}"));
        session
            .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::ToggleSettings)
            .unwrap_or_else(|e| panic!("open settings: {e}"));
        session
            .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::SetSettingsCategory(8))
            .unwrap_or_else(|e| panic!("open plugins: {e}"));
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild: {e}"));
        session
    }

    fn snapshot_overlay(
        session: &crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>,
        viewport: kpui::prelude::Size<kpui::prelude::Px>,
    ) -> kpui::runtime::DerivedFrameSnapshot {
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let scopes = session.scopes.all();
        let palette = {
            let c = state.0.controller.borrow();
            crate::workbench_app::theme::active_palette_for_state(&c, &state.0)
        };
        let input = kpui::runtime::CommittedFrameInput::new(
            session.runtime.kernel(),
            &scopes,
            session.runtime.style_table(),
            &palette,
            viewport,
            kpui::types::ScaleFactor::STANDARD_1X,
        );
        let mut pipeline = kpui::runtime::FramePipeline::default();
        pipeline
            .project_snapshot(&input)
            .unwrap_or_else(|e| panic!("project_snapshot: {e}"))
    }

    #[test]
    fn validation_banner_stays_strictly_inside_right_content_column() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "kode-w38-banner-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let viewport = kpui::prelude::Size::new(kpui::prelude::Px(900.0), kpui::prelude::Px(640.0));
        let session = open_plugins_with_invalid_jsonc(&dir, viewport);
        let snapshot = snapshot_overlay(&session, viewport);

        let kernel = session.runtime.kernel();
        let scope = session.scopes.overlay;
        let card = NodeKey::from_str("kode/settings/card");
        let sidebar = overlay_rect(&snapshot, kernel, scope, card.child(2).child(1), "sidebar");
        let content = overlay_rect(&snapshot, kernel, scope, card.child(2).child(2), "right_pane");
        let banner_node = card.child(2).child(2).child(2).child(9);
        let banner_row = overlay_rect(&snapshot, kernel, scope, banner_node, "banner_row");
        let banner_inner = overlay_rect(
            &snapshot,
            kernel,
            scope,
            banner_node.child(1),
            "banner_inner",
        );
        let banner_text = overlay_rect(
            &snapshot,
            kernel,
            scope,
            banner_node.child(3),
            "banner_text",
        );
        let sidebar_right = sidebar.origin.x.0 + sidebar.size.width.0;
        let content_right = content.origin.x.0 + content.size.width.0;
        let _ = std::fs::remove_dir_all(&dir);
        for (name, rect) in [
            ("banner", banner_row),
            ("inner", banner_inner),
            ("text", banner_text),
        ] {
            let left = rect.origin.x.0;
            let right = left + rect.size.width.0;
            assert!(
                left >= sidebar_right && right <= content_right,
                "{name}=({left}..{right}) escaped [{sidebar_right}..{content_right}]"
            );
        }
        let band_top = banner_row.origin.y.0 as f32;
        let band_bot = (banner_row.origin.y.0 + banner_row.size.height.0) as f32;
        let leaked: Vec<(f32, f32)> = session
            .runtime
            .frame_plan()
            .glyph_instances()
            .iter()
            .filter(|g| {
                g.pos[1] >= band_top
                    && g.pos[1] <= band_bot
                    && g.pos[0] >= sidebar.origin.x.0 as f32
                    && g.pos[0] < sidebar_right as f32
            })
            .map(|g| (g.pos[0], g.pos[1]))
            .collect();
        assert!(
            leaked.is_empty(),
            "banner glyphs leaked left of sidebar_right={sidebar_right}: {leaked:?}"
        );
        assert!(
            banner_inner.size.width.0 <= banner_row.size.width.0,
            "banner_inner width {} > banner_row width {}",
            banner_inner.size.width.0,
            banner_row.size.width.0
        );
    }
}
