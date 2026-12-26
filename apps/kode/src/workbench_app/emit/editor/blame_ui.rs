// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "WP-E5 Gutter Blame (176px) and Inline EOL Blame (900ms) emitters wired with Ctrl+Alt+Shift+A"
)]

//! `176px` Gutter Blame slot (`Ctrl+Alt+Shift+A`) and `900ms` delayed Inline EOL Blame Hover Card.
//!
//! Frozen editor left-gutter slot order:
//! `[Blame (176px, optional)] -> [Fold Chevron (14px)] -> [Diag Dot (8px)] -> [Line Number (auto)] -> [Git Gutter Bar (3px visual / 7px hit)]`.

use kode_git::{BLAME_IDLE_REFRESH_MS, BlameLineInfo};
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;

#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::GUTTER_BLAME_WIDTH_PX;
/// Hover delay before surfacing the rich Inline EOL Blame Hover Card (ms).
pub(crate) const EOL_BLAME_HOVER_DELAY_MS: u64 = 900;
/// Hide grace period after pointer exits the ghost text or Hover Card (ms).
pub(crate) const EOL_BLAME_HIDE_DELAY_MS: u64 = 160;
/// Idle debounce window matching `kode_git::BLAME_IDLE_REFRESH_MS` (ms).
pub(crate) const BLAME_IDLE_DEBOUNCE_MS: u64 = BLAME_IDLE_REFRESH_MS;

/// Formats a compact single-line Inline EOL Blame ghost label: `Alice, 2 days ago • summary`.
#[must_use]
pub(crate) fn format_inline_eol_blame(info: &BlameLineInfo, now_epoch_secs: i64) -> String {
    if info.is_uncommitted() {
        return "You, uncommitted • Not Committed Yet".to_owned();
    }
    let rel = format_relative_age(info.author_time_secs, now_epoch_secs);
    let author = truncate_author(&info.author, 16);
    let summary = truncate_author(&info.summary, 42);
    format!("{author}, {rel} • {summary}")
}

/// Formats a compact single-line label for the `176px` Gutter Blame slot.
#[must_use]
pub(crate) fn format_gutter_blame_cell(info: &BlameLineInfo, now_epoch_secs: i64) -> String {
    if info.is_uncommitted() {
        return "You · uncommitted".to_owned();
    }
    let rel = format_relative_age(info.author_time_secs, now_epoch_secs);
    let author = truncate_author(&info.author, 12);
    format!("{author} · {rel}")
}

/// Returns normalized `[0.15, 1.0]` recency intensity for the `3px` age stripe (newer = brighter).
#[must_use]
pub(crate) fn blame_age_intensity(author_time_secs: i64, now_epoch_secs: i64) -> f32 {
    let age_secs = now_epoch_secs.saturating_sub(author_time_secs).max(0) as f32;
    let one_year = 365.0 * 86_400.0;
    let ratio = (age_secs / one_year).clamp(0.0, 1.0);
    1.0 - ratio * 0.85
}

/// Emits trailing EOL inline blame ghost text **only** on the active caret line.
pub(crate) fn emit_active_line_eol_blame(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    line_number: u64,
    active: bool,
) {
    if !active || !context.shell.w6.blame_visible {
        return;
    }
    let Some((_, info, now_secs)) = context
        .shell
        .w6
        .blame_lines
        .iter()
        .find(|(ln, _, _)| *ln == line_number)
    else {
        return;
    };
    let label = format!("    {}", format_inline_eol_blame(info, *now_secs));
    writer.text_styled(node, context.styles.text.dim, &label);
}

/// Emits the `176px` Gutter Blame cell for one visible line.
pub(crate) fn emit_gutter_blame_cell(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    info: &BlameLineInfo,
    now_epoch_secs: i64,
) {
    let label = format_gutter_blame_cell(info, now_epoch_secs);
    let style = if info.is_uncommitted() {
        context.styles.text.accent
    } else {
        context.styles.text.dim
    };
    writer.text_styled(node, style, &label);
}

/// Emits the `900ms` delayed Inline EOL Blame Hover Card with OID, summary, and diff snippet.
pub(crate) fn emit_eol_blame_hover_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    info: &BlameLineInfo,
    diff_preview_lines: &[String],
) {
    let short_oid = info.oid.as_str().get(..8).unwrap_or(info.oid.as_str());
    writer.container(node, context.styles.shell.dock.commit_footer, |w| {
        let header = format!("{short_oid}  {}", info.author);
        w.text_styled(node.child(1), context.styles.text.title, &header);
        w.text_styled(node.child(2), context.styles.text.body, &info.summary);
        for (idx, line) in diff_preview_lines.iter().take(8).enumerate() {
            w.text_styled(node.child(10 + idx as u64), context.styles.text.dim, line);
        }
    });
}

fn format_relative_age(author_time_secs: i64, now_epoch_secs: i64) -> String {
    let delta = now_epoch_secs.saturating_sub(author_time_secs).max(0);
    if delta < 60 {
        "just now".to_owned()
    } else if delta < 3_600 {
        format!("{}m ago", delta / 60)
    } else if delta < 86_400 {
        format!("{}h ago", delta / 3_600)
    } else if delta < 30 * 86_400 {
        format!("{}d ago", delta / 86_400)
    } else if delta < 365 * 86_400 {
        format!("{}mo ago", delta / (30 * 86_400))
    } else {
        format!("{}y ago", delta / (365 * 86_400))
    }
}

fn truncate_author(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_inline_eol_blame_and_age_intensity() {
        let porcelain = concat!(
            "1234567890abcdef1234567890abcdef12345678 1 1 1\n",
            "author Alice\n",
            "author-time 1000\n",
            "summary fix: diff viewport clipping\n",
            "filename src/lib.rs\n",
            "\tpub fn main() {}\n",
        );
        let parsed = kode_git::parse_blame_porcelain(porcelain);
        let info = parsed
            .first()
            .unwrap_or_else(|| panic!("expected parsed blame line"));
        let ghost = format_inline_eol_blame(info, 1_000 + 2 * 86_400);
        assert!(ghost.contains("Alice, 2d ago"), "got {ghost}");
        assert!(ghost.contains("fix: diff viewport clipping"), "got {ghost}");
        assert!(format_inline_eol_blame(&BlameLineInfo::uncommitted(), 5_000).contains("uncommitted"));
        assert!(blame_age_intensity(1_000, 1_000) > blame_age_intensity(1_000, 1_000 + 400 * 86_400));
    }
}
