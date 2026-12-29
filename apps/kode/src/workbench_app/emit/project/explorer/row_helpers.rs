// @author kongweiguang
#![deny(unsafe_code)]

//! Display-path cleanup, Git dirty-dot propagation, and filename dimming helpers for Explorer rows.

use kode_core::workspace::GitFileStatus;
use kpui::prelude::{NodeKey, Point, Px, SlotWriter, StyleId};
use kpui::types::{Color, LayoutOverride, LayoutOverrideFlags, VectorCommand};

use crate::explorer::is_dirty_status;
use crate::theme::metrics::{TREE_INDENT, TREE_ROW as ROW_HEIGHT_PX};
use crate::workbench_app::chrome::tokens::{
    CONTROL_GAP, FILE_ICON_GRID_PX, RADIUS_ROW, font_scale, spacing,
};
use crate::workbench_app::emit::common::{RenderContext, git_style};
use crate::workbench_app::font_metrics::{text_width_px, truncate_prefix_with_ellipsis};

/// Diameter of Winc's centered filled directory Git dirty dot (logical pixels).
pub(super) const GIT_DOT_PX: f32 = 6.0;
/// Slot width housing the centered directory Git dirty dot (logical pixels).
const GIT_DOT_SLOT_PX: f32 = 12.0;

/// Returns whether an Explorer row matches the active editor tab path (separator-normalized).
pub(super) fn is_active_editor_file(active_path: &str, row_path: &str, directory: bool) -> bool {
    if directory || active_path.is_empty() || row_path.is_empty() {
        return false;
    }
    let norm = |p: &str| p.replace('\\', "/");
    norm(active_path) == norm(row_path)
}

/// Builds a smooth rounded-rectangle polygon for subtle pill backdrops and error rings.
pub(super) fn rounded_rect_points(w: f32, h: f32, radius: f32) -> Vec<Point<Px>> {
    let r = radius.max(0.0).min(w.min(h) * 0.5);
    if r <= 0.01 {
        return vec![
            Point::new(Px(0.0), Px(0.0)),
            Point::new(Px(w), Px(0.0)),
            Point::new(Px(w), Px(h)),
            Point::new(Px(0.0), Px(h)),
        ];
    }
    let corners = [
        (w - r, r, -std::f32::consts::FRAC_PI_2, 0.0),
        (w - r, h - r, 0.0, std::f32::consts::FRAC_PI_2),
        (r, h - r, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (r, r, std::f32::consts::PI, std::f32::consts::PI * 1.5),
    ];
    let mut pts = Vec::with_capacity(16);
    for (cx, cy, start, end) in corners {
        for step in 0..=3 {
            let t = step as f32 / 3.0;
            let angle = start + (end - start) * t;
            pts.push(Point::new(Px(cx + r * angle.cos()), Px(cy + r * angle.sin())));
        }
    }
    pts
}

/// Emits Winc's subtle `current_file` rounded-pill tint behind an unselected active editor row.
pub(super) fn emit_current_file_backdrop(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    pill_w: f32,
    pill_h: f32,
) {
    let dark = context.shell.theme == crate::workbench_app::theme::UiTheme::Dark;
    let ink = if dark { Color::WHITE } else { Color::BLACK };
    let tint = kpui::kit::with_alpha(ink, if dark { 0.08 } else { 0.07 });
    let points = rounded_rect_points(pill_w, pill_h, RADIUS_ROW);
    writer.canvas(
        node,
        context.styles.shell.dock.body,
        vec![VectorCommand::FillPolygon {
            points,
            color: tint,
        }],
    );
    if let Ok(ov) = LayoutOverride::new_checked(
        pill_w,
        pill_h,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H | LayoutOverrideFlags::LOCAL_OFFSET,
    ) {
        writer.set_layout_override(ov);
    }
}

/// Returns the cleaned, dimmed workspace path rendered beside a depth-0 root folder row.
pub(super) fn root_row_display_path(
    context: &RenderContext<'_>,
    row: &crate::explorer::ExplorerRow,
) -> Option<String> {
    let path = root_row_display_path_parts(row.depth, &row.path, context.workspace_root)?;
    let budget = root_path_budget_px(context, &row.label);
    Some(truncate_prefix_with_ellipsis(
        &path,
        budget,
        font_scale().sm().0,
    ))
}

/// Reserves chevron, icon, label, row padding, and trailing indicator widths before the path.
fn root_path_budget_px(context: &RenderContext<'_>, label: &str) -> f32 {
    let sp = spacing();
    let label_w = text_width_px(label, font_scale().base().0);
    let fixed =
        sp.s6().0 * 2.0 + TREE_INDENT + FILE_ICON_GRID_PX + CONTROL_GAP.0 * 3.0 + 16.0 + 4.0;
    (super::left_dock_width_px(context) - fixed - label_w).max(0.0)
}

/// Resolves a root-row display path without exposing Windows verbatim prefixes to the UI.
pub(super) fn root_row_display_path_parts(
    depth: u16,
    row_path: &str,
    workspace_root: &str,
) -> Option<String> {
    if depth != 0 {
        return None;
    }
    let raw = if row_path.is_empty() {
        workspace_root
    } else {
        row_path
    };
    let cleaned = strip_windows_verbatim_prefix(raw);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Removes `\\?\` / `//?/` verbatim prefixes from a display-only workspace path.
pub(super) fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = strip_ascii_prefix(path, r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = strip_ascii_prefix(path, "//?/UNC/") {
        return format!("//{rest}");
    }
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        return rest.to_owned();
    }
    if let Some(rest) = path.strip_prefix("//?/") {
        return rest.to_owned();
    }
    path.to_owned()
}

/// Matches an ASCII path prefix without treating UNC casing as significant.
fn strip_ascii_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let head = path.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| path.get(prefix.len()..))
        .flatten()
}

/// Emits a file Git badge or Winc's centered `6x6` filled circle for dirty directories.
pub(super) fn emit_row_git_indicator(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    row: &crate::explorer::ExplorerRow,
) {
    if let Some(text) = row.badge {
        writer.text_static(parent.child(5), git_style(context, row.status), text);
    } else if row.has_children
        && (row.dirty_descendant
            || is_dirty_status(row.status)
            || has_dirty_git_descendant(context, &row.path))
    {
        let dot_color = context.shell.theme.colors().accent;
        let slot_h = ROW_HEIGHT_PX - 2.0;
        writer.canvas(
            parent.child(5),
            context.styles.shell.dock.body,
            vec![VectorCommand::FillCircle {
                center: Point::new(Px(GIT_DOT_SLOT_PX * 0.5), Px(slot_h * 0.5)),
                radius: Px(GIT_DOT_PX * 0.5),
                color: dot_color,
            }],
        );
        if let Ok(ov) = LayoutOverride::new_checked(
            GIT_DOT_SLOT_PX,
            slot_h,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
        ) {
            writer.set_layout_override(ov);
        }
    }
}

/// Checks live Git status entries across the active and secondary repos so collapsed folders show a dirty dot.
fn has_dirty_git_descendant(context: &RenderContext<'_>, dir_path: &str) -> bool {
    dir_has_dirty_git_entry(
        &context.view.commit_folders,
        &context.view.commit_entries,
        dir_path,
    ) || multi_repo_dir_has_dirty_entry(&context.shell.w6.git_multi, dir_path)
}

/// Checks whether any discovered sub-repository holds dirty changes under `dir_path`.
fn multi_repo_dir_has_dirty_entry(
    multi: &crate::workbench_app::controller::git_multi_repo::GitMultiRepoUi,
    dir_path: &str,
) -> bool {
    if !multi.is_multi_repo() {
        return false;
    }
    let normalized = dir_path.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    multi.commit_groups.iter().any(|group| {
        if group.entries.is_empty() {
            return false;
        }
        let prefix = crate::workbench_app::controller::git_multi_repo::normalize_repo_prefix(
            &group.relative_path,
        );
        if trimmed.is_empty() || prefix == trimmed {
            return true;
        }
        if prefix.starts_with(trimmed) && prefix.as_bytes().get(trimmed.len()) == Some(&b'/') {
            return true;
        }
        group.entries.iter().any(|entry| {
            let rel = entry.path().replace('\\', "/");
            let full = if prefix.is_empty() {
                rel
            } else {
                format!("{prefix}/{rel}")
            };
            full.starts_with(trimmed) && full.as_bytes().get(trimmed.len()) == Some(&b'/')
        })
    })
}

/// Pure helper checking whether any uncommitted Git change sits under `dir_path`.
pub(crate) fn dir_has_dirty_git_entry(
    commit_folders: &std::collections::BTreeMap<String, kode_git::FolderStateSummary>,
    commit_entries: &[kode_git::ChangeTreeEntry],
    dir_path: &str,
) -> bool {
    let normalized = dir_path.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        return !commit_entries.is_empty();
    }
    if commit_folders.contains_key(trimmed) {
        return true;
    }
    commit_entries.iter().any(|entry| {
        let p = entry.path().replace('\\', "/");
        p.starts_with(trimmed) && p.as_bytes().get(trimmed.len()) == Some(&b'/')
    })
}

/// Returns whether a filename should render dimmed regardless of Git status.
pub(super) fn is_dimmed_filename(label: &str) -> bool {
    label.eq_ignore_ascii_case(".gitignore")
}

/// Applies `base`-sized dimmed styling for `.gitignore` / ignored files and Git status tints.
///
/// Using the dedicated `explorer_git_*` styles prevents filenames from shrinking to the `xs`/`sm`
/// font sizes reserved for compact trailing `M`/`U` badges and secondary metadata.
pub(super) fn file_label_style(
    context: &RenderContext<'_>,
    label: &str,
    status: GitFileStatus,
) -> StyleId {
    let text = &context.styles.text;
    if is_dimmed_filename(label) || status == GitFileStatus::Ignored {
        return text.explorer_git_ignored;
    }
    match status {
        GitFileStatus::Clean => text.body,
        GitFileStatus::Added => text.explorer_git_added,
        GitFileStatus::Modified => text.explorer_git_modified,
        GitFileStatus::Deleted => text.explorer_git_deleted,
        GitFileStatus::Untracked => text.explorer_git_untracked,
        GitFileStatus::Ignored => text.explorer_git_ignored,
        GitFileStatus::Conflict => text.explorer_git_conflict,
    }
}
