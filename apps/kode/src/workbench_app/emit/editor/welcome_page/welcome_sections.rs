// @author kongweiguang
#![deny(unsafe_code)]

//! Welcome footer, shared action/pill emitters, fixed-slot layout helpers, and path labels.
//!
//! This module stays deliberately flat: each helper is used directly by the Welcome page and the
//! only dimension sources are `chrome/tokens.rs` values or the returned `WelcomeMetrics`.

use kode_core::i18n::LocaleId;
use kpui::kernel::FocusSpec;
use kpui::prelude::{
    BoundAction, IconId, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter,
    StyleId,
};

use super::welcome_styles::WelcomeStyles;
use crate::icons::KodeIcon;
use crate::keymap::effective_shortcut_for_command;
use crate::theme::KodeThemeId;
use crate::workbench_app::chrome::tokens;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::{app_locale, tr};
use crate::workbench_app::messages::settings_h3::SettingsH3Action;
use crate::workbench_app::startup_view::WelcomeRouteAction;

pub(super) use super::welcome_styles::{RECENT_ACTION_GAP_PX, RECENT_ACTION_SLOT_PX};

/// Longest path rendered in one recent row before a Unicode-safe left ellipsis is applied.
pub(super) const MAX_PATH_CHARS: usize = 40;
/// Longest project display name rendered before a Unicode-safe right ellipsis is applied.
pub(super) const MAX_NAME_CHARS: usize = 28;

/// Emits the restrained Quick Setup / Shortcuts footer below a hairline divider.
pub(super) fn emit_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
) {
    writer.begin_container(node, styles.column());
    writer.begin_container(node.child(1), styles.divider());
    writer.end();
    vertical_gap(
        writer,
        node.child(2),
        tokens::spacing().s8().0,
        styles.spacer(),
    );
    if styles.metrics.preferences_stacked {
        emit_theme_group(writer, context, node.child(3), styles);
        emit_language_group(writer, context, node.child(4), styles);
        emit_startup_row(writer, context, node.child(5), styles);
        vertical_gap(
            writer,
            node.child(6),
            tokens::spacing().s8().0,
            styles.spacer(),
        );
        emit_shortcut_help(writer, styles, node.child(7));
    } else {
        emit_preferences_row(writer, context, node.child(3), styles);
        emit_startup_row(writer, context, node.child(4), styles);
        vertical_gap(
            writer,
            node.child(5),
            tokens::spacing().s8().0,
            styles.spacer(),
        );
        emit_shortcut_help(writer, styles, node.child(6));
    }
    writer.end();
}

/// Emits theme and language quick switches on one restrained low-contrast line.
fn emit_preferences_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
) {
    writer.begin_container(node, styles.compact_row());
    emit_theme_group(writer, context, node.child(1), styles);
    horizontal_gap(
        writer,
        node.child(2),
        tokens::spacing().s16().0,
        styles.spacer(),
    );
    emit_language_group(writer, context, node.child(3), styles);
    writer.end();
}

/// Emits the theme label and three preset pills inside an existing compact row.
fn emit_theme_group(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
) {
    writer.begin_container(node, styles.compact_row());
    writer.text_styled(node.child(1), styles.muted(), &tr("welcome-theme-label"));
    horizontal_gap(
        writer,
        node.child(2),
        tokens::spacing().s8().0,
        styles.spacer(),
    );
    let active_theme = context.shell.settings.v5.selected_theme_id.as_str();
    let presets: [(u8, KodeThemeId, &str); 3] = [
        (0, KodeThemeId::Dark, "welcome-theme-dark"),
        (4, KodeThemeId::Light, "welcome-theme-light"),
        (3, KodeThemeId::ContrastDark, "welcome-theme-hc"),
    ];
    for (pos, (idx, preset, label_key)) in presets.into_iter().enumerate() {
        let label = tr(label_key);
        let action = context
            .routes
            .settings_h3
            .bind(SettingsH3Action::SetThemePreset(idx).encode());
        emit_pill(
            writer,
            context,
            node.child(10 + pos as u64),
            styles,
            &label,
            active_theme == preset.id(),
            action,
        );
    }
    writer.end();
}

/// Emits the language label and two locale pills inside an existing compact row.
fn emit_language_group(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
) {
    writer.begin_container(node, styles.compact_row());
    writer.text_styled(node.child(1), styles.muted(), &tr("welcome-language-label"));
    horizontal_gap(
        writer,
        node.child(2),
        tokens::spacing().s8().0,
        styles.spacer(),
    );
    let active = app_locale();
    let langs: [(u8, LocaleId, &str); 2] = [
        (0, LocaleId::ZhCn, "welcome-language-zh"),
        (1, LocaleId::EnUs, "welcome-language-en"),
    ];
    for (pos, (idx, locale, label_key)) in langs.into_iter().enumerate() {
        let label = tr(label_key);
        let action = context
            .routes
            .settings_h3
            .bind(SettingsH3Action::SetLocale(idx).encode());
        emit_pill(
            writer,
            context,
            node.child(10 + pos as u64),
            styles,
            &label,
            active == locale,
            action,
        );
    }
    writer.end();
}

/// Emits the persisted startup-view selector without competing with Start/Recent.
fn emit_startup_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
) {
    writer.begin_container(node, styles.compact_row());
    writer.text_styled(node.child(1), styles.muted(), &tr("common-startup-label"));
    horizontal_gap(
        writer,
        node.child(2),
        tokens::spacing().s8().0,
        styles.spacer(),
    );
    let active = crate::workbench_app::startup_view::StartupViewMode::from_jsonc_source(
        &context.shell.settings.jsonc_source,
    )
    .unwrap_or_default();
    for (pos, mode) in crate::workbench_app::startup_view::StartupViewMode::ALL
        .into_iter()
        .enumerate()
    {
        let label = tr(mode.label_key());
        let action = context
            .routes
            .welcome_action
            .bind(WelcomeRouteAction::SetStartupView(pos as u8).encode());
        emit_pill(
            writer,
            context,
            node.child(10 + pos as u64),
            styles,
            &label,
            active == mode,
            action,
        );
    }
    writer.end();
}

/// Emits 3–5 core shortcuts as low-contrast keycap hints in two or four columns.
fn emit_shortcut_help(writer: &mut SlotWriter, styles: &WelcomeStyles<'_>, node: NodeKey) {
    let entries: [(&str, &str); 4] = [
        ("welcome-shortcut-search", "search.everywhere"),
        ("welcome-shortcut-files", "quickopen.files"),
        ("welcome-shortcut-actions", "quickopen.actions"),
        ("welcome-shortcut-settings", "view.settings"),
    ];
    let columns = styles.metrics.shortcut_columns.max(1);
    for (row_idx, chunk) in entries.chunks(columns).enumerate() {
        let row = node.child(100 + row_idx as u64);
        writer.begin_container(row, styles.compact_row());
        for (idx, (label_key, command_id)) in chunk.iter().enumerate() {
            if idx > 0 {
                horizontal_gap(
                    writer,
                    row.child(10 + idx as u64 * 10),
                    tokens::spacing().s16().0,
                    styles.spacer(),
                );
            }
            let Some(chord) = effective_shortcut_for_command(command_id) else {
                continue;
            };
            let group = row.child(1 + idx as u64 * 10);
            writer.begin_container(group, styles.compact_row());
            writer.begin_container(group.child(1), styles.keycap());
            writer.text_styled(group.child(1).child(1), styles.status(), chord);
            writer.end();
            horizontal_gap(
                writer,
                group.child(2),
                tokens::spacing().s6().0,
                styles.spacer(),
            );
            writer.text_styled(group.child(3), styles.dim(), &tr(label_key));
            writer.end();
        }
        writer.end();
    }
}

/// Emits one Start action row with icon, label, flexible spacer, and real keycap pill.
pub(super) fn emit_action_row(
    writer: &mut SlotWriter,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    icon: KodeIcon,
    label: &str,
    shortcut_id: Option<&str>,
    action: BoundAction,
) {
    writer.begin_container(node, styles.action_row());
    apply_fixed_height(writer, styles.metrics.action_row_h);
    writer.on_click(action);
    writer.on_key_event(action);
    writer.set_focus_spec(FocusSpec::tab_stop(0));
    writer.a11y(SemanticRole::Button, label);
    writer.icon_source(node.child(1), icon.source(), styles.accent());
    writer.text_styled(node.child(2), styles.body(), label);
    writer.begin_container(node.child(3), styles.spacer());
    writer.end();
    if let Some(chord) = shortcut_id.and_then(effective_shortcut_for_command) {
        writer.begin_container(node.child(4), styles.keycap());
        writer.text_styled(node.child(4).child(1), styles.status(), chord);
        writer.end();
    }
    writer.end();
}

/// Emits one compact toggle/button pill with keyboard focus and Enter key binding.
fn emit_pill(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    label: &str,
    selected: bool,
    action: BoundAction,
) {
    // The topbar pill is the shared compact control that carries an explicit FOCUS_VISIBLE
    // variant, so keyboard users always see a focus ring; selected state uses accent ink.
    let style = context.styles.shell.frame.topbar_pill;
    let ink = if selected {
        styles.accent()
    } else {
        styles.body()
    };
    writer.begin_container(node, style);
    writer.on_click(action);
    writer.on_key_event(action);
    writer.set_focus_spec(FocusSpec::tab_stop(0));
    writer.a11y(SemanticRole::ToggleButton, label);
    writer.text_styled(node.child(1), ink, label);
    writer.end();
}

/// Emits a fixed square icon action (Pin/Remove) with explicit accessible naming.
#[allow(
    clippy::too_many_arguments,
    reason = "Emission params keep icon ink, route, role, and label explicit"
)]
pub(super) fn emit_icon_action(
    writer: &mut SlotWriter,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    icon: IconId,
    icon_ink: StyleId,
    action: BoundAction,
    role: SemanticRole,
    label: &str,
) {
    writer.begin_container(node, styles.icon_button());
    writer.on_click(action);
    writer.on_key_event(action);
    writer.set_focus_spec(FocusSpec::tab_stop(0));
    writer.a11y(role, label);
    writer.icon(node.child(1), icon, icon_ink);
    writer.end();
}

/// Emits a fixed-height transparent vertical gap using only token-derived pixels.
pub(super) fn vertical_gap(writer: &mut SlotWriter, node: NodeKey, height: f32, style: StyleId) {
    writer.begin_container(node, style);
    apply_fixed_height(writer, height);
    writer.end();
}

/// Emits a fixed-width transparent horizontal gap using only token-derived pixels.
pub(super) fn horizontal_gap(writer: &mut SlotWriter, node: NodeKey, width: f32, style: StyleId) {
    writer.begin_container(node, style);
    apply_fixed_width(writer, width);
    writer.end();
}

/// Applies a finite fixed width to the most recently opened slot.
pub(super) fn apply_fixed_width(writer: &mut SlotWriter, width: f32) {
    if let Ok(spec) =
        LayoutOverride::new_checked(width, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W)
    {
        writer.set_layout_override(spec);
    }
}

/// Applies a finite fixed height to the most recently opened slot.
pub(super) fn apply_fixed_height(writer: &mut SlotWriter, height: f32) {
    if let Ok(spec) =
        LayoutOverride::new_checked(0.0, height, 0.0, 0.0, LayoutOverrideFlags::FIXED_H)
    {
        writer.set_layout_override(spec);
    }
}

/// Applies a finite fixed width and height to the most recently emitted canvas/slot.
pub(super) fn apply_fixed_box(writer: &mut SlotWriter, width: f32, height: f32) {
    if let Ok(spec) = LayoutOverride::new_checked(
        width,
        height,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(spec);
    }
}

/// Strips Windows extended-length verbatim prefixes and char-safely left-elides long paths.
pub(super) fn format_recent_path(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let stripped = normalized.strip_prefix("//?/").unwrap_or(&normalized);
    let chars: Vec<char> = stripped.chars().collect();
    if chars.len() <= MAX_PATH_CHARS {
        return stripped.to_owned();
    }
    let tail: String = chars[chars.len() - (MAX_PATH_CHARS - 1)..].iter().collect();
    format!("…{tail}")
}

/// Char-safely truncates a display label so CJK names never split a UTF-8 sequence.
pub(super) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars || max_chars == 0 {
        return text.to_owned();
    }
    let mut out: String = chars[..max_chars.saturating_sub(1)].iter().collect();
    out.push('…');
    out
}

/// Returns a stable palette badge index derived from the workspace path.
pub(super) fn badge_index(path: &str) -> usize {
    path.chars()
        .fold(0usize, |acc, ch| acc.wrapping_add(ch as usize))
}

/// Returns the uppercase first character for a project avatar badge.
pub(super) fn initial_for(display_name: &str) -> String {
    let mut chars = display_name.trim().chars();
    let Some(first) = chars.next() else {
        return String::from("K");
    };
    first.to_uppercase().next().unwrap_or('K').to_string()
}

#[cfg(test)]
mod unit_tests {
    use super::{MAX_PATH_CHARS, format_recent_path, truncate_chars};

    #[test]
    fn formats_verbatim_and_cjk_paths_without_splitting_characters() {
        assert_eq!(format_recent_path(r"\\?\C:\kong\kpui"), "C:/kong/kpui");
        let long =
            "//?/C:/用户/文档/非常/深层/项目/名称/非常长的中文目录/再下一层/再下一层/最终项目名称";
        let out = format_recent_path(long);
        assert!(out.starts_with('…'));
        assert!(out.chars().count() <= MAX_PATH_CHARS);
        assert!(out.ends_with("最终项目名称"));
        assert!(!out.contains("//?/"));
    }

    #[test]
    fn truncates_names_char_safely() {
        assert_eq!(truncate_chars("short", 8), "short");
        let out = truncate_chars("超长中文项目名称示例文本", 8);
        assert_eq!(out.chars().count(), 8);
        assert!(out.ends_with('…'));
    }
}
