// @author kongweiguang
#![deny(unsafe_code)]

//! Display-path cleanup, Git dirty-dot propagation, and filename dimming helpers for Explorer rows.

use kpui::prelude::{NodeKey, Point, Px, SlotWriter};

use crate::explorer::is_dirty_status;
use crate::theme::metrics::TREE_INDENT;
use crate::workbench_app::chrome::tokens::{
    CONTROL_GAP, FILE_ICON_GRID_PX, font_scale, spacing,
};
use crate::workbench_app::emit::common::{RenderContext, git_style};
use crate::workbench_app::font_metrics::{text_width_px, truncate_prefix_with_ellipsis};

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
    let cleaned = kode_core::strip_verbatim_prefix(raw);
    (!cleaned.is_empty()).then(|| cleaned.into_owned())
}

/// Emits a file Git badge or centered `6x6` filled circle for dirty directories.
pub(super) fn emit_row_git_indicator(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    parent: NodeKey,
    row: &crate::explorer::ExplorerRow,
    is_selected: bool,
) {
    let selected_dark =
        is_selected && context.shell.theme == crate::workbench_app::theme::UiTheme::Dark;
    if let Some(text) = row.badge {
        let style = if selected_dark {
            context.styles.text.white
        } else {
            git_style(context, row.status)
        };
        writer.text_static(parent.child(5), style, text);
    } else if row.has_children
        && (row.dirty_descendant
            || is_dirty_status(row.status)
            || super::git_dir_status::lookup_dir_git_status(context, &row.path).1)
    {
        let dot_style = if selected_dark {
            context.styles.shell.dock.explorer_dirty_dot_white
        } else {
            context.styles.shell.dock.explorer_dirty_dot
        };
        let slot = parent.child(5);
        writer.begin_container(slot, context.styles.shell.dock.explorer_dirty_dot_slot);
        writer.begin_container(slot.child(1), dot_style);
        writer.end();
        writer.end();
    }
}

/// Pure helper checking whether any uncommitted Git change sits under `dir_path`.
#[cfg(test)]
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
