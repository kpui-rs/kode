// @author kongweiguang
#![deny(unsafe_code)]

//! Minimalist Welcome action/link emitters, fixed-slot helpers, and directory-path formatters.

use kpui::kernel::FocusSpec;
use kpui::prelude::{
    BoundAction, LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter, StyleId,
};

use super::welcome_styles::WelcomeStyles;
use crate::icons::KodeIcon;

pub(super) use super::welcome_styles::{RECENT_ACTION_GAP_PX, RECENT_ACTION_SLOT_PX};

/// Maximum project display name characters before a Unicode-safe right ellipsis is appended.
pub(super) const MAX_NAME_CHARS: usize = 32;
/// Maximum parent directory characters before a Unicode-safe left ellipsis is applied.
pub(super) const MAX_PATH_CHARS: usize = 44;

/// Emits one Start link row with a 16px outline icon and accent-blue label.
pub(super) fn emit_start_link_row(
    writer: &mut SlotWriter,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    icon: KodeIcon,
    label: &str,
    action: BoundAction,
) {
    writer.begin_container(node, styles.link_row());
    apply_fixed_height(writer, styles.metrics.action_row_h);
    writer.on_click(action);
    writer.on_key_event(action);
    writer.set_focus_spec(FocusSpec::tab_stop(0));
    writer.a11y(SemanticRole::Button, label);
    let display = display_ellipsis(label);
    writer.icon_source(node.child(1), icon.source(), styles.accent());
    writer.text_styled(node.child(2), styles.accent(), &display);
    writer.begin_container(node.child(3), styles.spacer());
    writer.end();
    writer.end();
}

/// Emits a text-only accent-blue link row (used for the `More...` recent overflow trigger).
pub(super) fn emit_more_link_row(
    writer: &mut SlotWriter,
    node: NodeKey,
    styles: &WelcomeStyles<'_>,
    label: &str,
    action: BoundAction,
) {
    writer.begin_container(node, styles.link_row());
    apply_fixed_height(writer, styles.metrics.recent_row_h);
    writer.on_click(action);
    writer.on_key_event(action);
    writer.set_focus_spec(FocusSpec::tab_stop(0));
    writer.a11y(SemanticRole::Button, label);
    let display = display_ellipsis(label);
    writer.text_styled(node.child(1), styles.accent(), &display);
    writer.begin_container(node.child(2), styles.spacer());
    writer.end();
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
    icon: KodeIcon,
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
    writer.icon_source(node.child(1), icon.source(), icon_ink);
    writer.end();
}

/// Emits a fixed-height transparent vertical spacer.
pub(super) fn vertical_gap(writer: &mut SlotWriter, node: NodeKey, height: f32, style: StyleId) {
    writer.begin_container(node, style);
    apply_fixed_height(writer, height);
    writer.end();
}

/// Emits a fixed-width transparent horizontal spacer.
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

/// Applies finite fixed width and height to the most recently opened slot.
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

/// Formats the parent directory of a recent workspace path, stripping Windows verbatim prefixes.
pub(super) fn format_recent_parent_dir(raw: &str) -> String {
    let stripped = kode_core::strip_verbatim_prefix(raw);
    let trimmed = stripped.trim_end_matches(['\\', '/']);
    let parent = trimmed
        .rsplit_once(['\\', '/'])
        .map_or(
            trimmed,
            |(dir, _leaf)| {
                if dir.is_empty() { trimmed } else { dir }
            },
        );
    let chars: Vec<char> = parent.chars().collect();
    if chars.len() <= MAX_PATH_CHARS {
        return parent.to_owned();
    }
    let tail: String = chars[chars.len() - (MAX_PATH_CHARS - 1)..].iter().collect();
    format!("…{tail}")
}

/// Replaces trailing ASCII `"..."` with hinted Unicode ellipsis so dots never coalesce at 13px.
pub(super) fn display_ellipsis(label: &str) -> std::borrow::Cow<'_, str> {
    if let Some(stem) = label.strip_suffix("...") {
        std::borrow::Cow::Owned(format!("{stem}\u{2026}"))
    } else {
        std::borrow::Cow::Borrowed(label)
    }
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

#[cfg(test)]
mod unit_tests {
    use super::{MAX_PATH_CHARS, format_recent_parent_dir, truncate_chars};

    #[test]
    fn formats_parent_dir_and_cjk_paths_without_splitting_characters() {
        assert_eq!(
            format_recent_parent_dir(r"\\?\C:\kong\projects\emr"),
            r"C:\kong\projects"
        );
        assert_eq!(
            format_recent_parent_dir(r"C:\dev\rust\kerminal\"),
            r"C:\dev\rust"
        );
        let long = r"\\?\C:\用户\文档\非常\深层\项目\名称\非常长的中文目录\再下一层\再下一层\再下一层\再下一层\最终目录\项目";
        let out = format_recent_parent_dir(long);
        assert!(out.starts_with('…'));
        assert!(out.chars().count() <= MAX_PATH_CHARS);
        assert!(out.ends_with("最终目录"));
        assert!(!out.contains(r"\\?\"));
    }

    #[test]
    fn truncates_names_char_safely() {
        assert_eq!(truncate_chars("short", 8), "short");
        let out = truncate_chars("超长中文项目名称示例文本", 8);
        assert_eq!(out.chars().count(), 8);
        assert!(out.ends_with('…'));
    }
}
