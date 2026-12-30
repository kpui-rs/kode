// @author kongweiguang
#![deny(unsafe_code)]

//! LIFO closed-tab capture and reopen helpers shared by keyboard, mouse, palette, and menu paths.

use std::path::{Path, PathBuf};

use kode_core::services::ViewId;
use kpui::dock::DockTree;
use kpui::types::ScopeId;

use super::ClosedTabRecord;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::split_groups::EditorGroupId;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::picker::key_recorder::RecordedBinding;
use crate::workbench_app::shell_state::ActiveInput;

/// Canonical keymap action ID bound to `Ctrl+Shift+T` by default in desktop IDE and VS Code presets.
pub(crate) const REOPEN_CLOSED_TAB_ACTION_ID: &str = "view.reopenClosedTab";

/// Returns whether a user override has remapped `view.reopenClosedTab` away from its default chord.
#[must_use]
pub(crate) fn reopen_shortcut_is_overridden(overrides: &[RecordedBinding]) -> bool {
    overrides.iter().any(|binding| {
        crate::workbench_app::input::keymap::canonical_action_id(&binding.action_id)
            == REOPEN_CLOSED_TAB_ACTION_ID
    })
}

/// Captures a restorable `ClosedTabRecord` for `view_id` before closing it.
///
/// Virtual Welcome/Untitled tabs without a backing file on disk are skipped so `Ctrl+Shift+T`
/// never pollutes the LIFO stack with unopenable placeholders.
fn capture_closed_tab(
    controller: &KodeWorkbench,
    view_id: ViewId,
) -> Option<(u64, ClosedTabRecord)> {
    let rel = controller.display_path_for_view(view_id)?;
    let root_str = controller.workspace_root_str();
    let root = Path::new(&root_str);
    if is_virtual_tab_label(&rel, root) {
        return None;
    }
    let tab_index = controller
        .live_tab_view_ids()
        .iter()
        .position(|&raw| raw == view_id.raw())
        .unwrap_or(0);
    let (cursor, scroll_y) = if controller.active_view_id() == Some(view_id) {
        let loc = controller.active_nav_location();
        let line = loc
            .as_ref()
            .map_or(1_u32, |(_, l, _)| (*l).clamp(1, u32::MAX as u64) as u32);
        let col = loc
            .as_ref()
            .map_or(1_u32, |(_, _, c)| (*c).clamp(1, u32::MAX as u64) as u32);
        let scroll = controller.active_view_state().scroll_line as f32;
        ((line, col), scroll)
    } else {
        ((1, 1), 0.0)
    };
    let pane_id = DockTree::new().root();
    Some((
        view_id.raw(),
        ClosedTabRecord {
            path: PathBuf::from(rel),
            cursor,
            scroll_y,
            pane_id,
            tab_index,
        },
    ))
}

/// Closes `view_id` (optionally scoped to `group`) and records it only if it actually closed.
///
/// Dirty tabs kept alive by the unsaved-change blocker remain in `registry_view_ids()` and are
/// therefore never pushed onto `closed_tabs` prematurely.
pub(crate) fn close_view_and_record(
    state: &mut WorkbenchState,
    view_id: ViewId,
    group: Option<EditorGroupId>,
) -> Result<(), String> {
    let (snapshot, close_res, still_open) = {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let snapshot = capture_closed_tab(&controller, view_id);
        let close_res = match group {
            Some(g) => controller.close_view_in_split_group(g, view_id),
            None => controller.close_view(view_id),
        };
        let still_open = controller.registry_view_ids().contains(&view_id);
        (snapshot, close_res, still_open)
    };
    if close_res.is_ok()
        && !still_open
        && let Some((raw, record)) = snapshot
    {
        state.shell.w6.tabs_ui.record_closed(raw, record);
    }
    close_res
}

/// Closes each clean view in `views` within `group` and raises the unsaved-change blocker for at
/// most the first dirty last view without overwriting pending close state or losing unsaved edits.
pub(crate) fn close_views_and_record(
    state: &mut WorkbenchState,
    group: EditorGroupId,
    views: &[ViewId],
) {
    let mut dirty_candidates = Vec::new();
    let mut clean_candidates = Vec::new();
    if let Ok(controller) = state.controller.try_borrow() {
        for &vid in views {
            let shared = controller
                .registry_view_ids()
                .iter()
                .filter(|&&other| {
                    other != vid
                        && controller.display_path_for_view(other)
                            == controller.display_path_for_view(vid)
                })
                .count()
                > 0;
            if controller.is_view_dirty(vid) && !shared {
                dirty_candidates.push(vid);
            } else {
                clean_candidates.push(vid);
            }
        }
    } else {
        clean_candidates.extend_from_slice(views);
    }
    for view_id in clean_candidates {
        let _ = close_view_and_record(state, view_id, Some(group));
    }
    if let Some(&first_dirty) = dirty_candidates.first() {
        let _ = state.controller.try_borrow_mut().map(|mut c| {
            let _ = c.request_close_view_in_group(group, first_dirty);
        });
    }
}

/// Reopens the most recently closed tab in strict LIFO order.
///
/// Already-open paths, deleted files, and unopenable entries are skipped gracefully without
/// panicking, setting an error loop, or altering existing tabs. Returns `true` when a tab was
/// restored and focused.
pub(crate) fn reopen_closed_tab(state: &mut WorkbenchState) -> bool {
    while let Some(record) = state.shell.w6.tabs_ui.closed_tabs.pop() {
        let raw_path = record.path.to_string_lossy().replace('\\', "/");
        if raw_path.is_empty() {
            continue;
        }
        let reopened_raw = {
            let Ok(mut controller) = state.controller.try_borrow_mut() else {
                return false;
            };
            let root_str = controller.workspace_root_str();
            let root = Path::new(&root_str);
            if is_path_already_open(&controller, root, &raw_path) {
                continue;
            }
            if !resolve_candidate_path(root, &raw_path).is_file() {
                continue;
            }
            let line = u64::from(record.cursor.0.max(1));
            let col = u64::from(record.cursor.1.max(1));
            let Ok(opened) = controller.open_file_at(&raw_path, line, col) else {
                continue;
            };
            if record.scroll_y.is_finite() && record.scroll_y >= 0.0 {
                controller.restore_lsp_scroll_line(record.scroll_y.round() as u64);
            }
            opened.view_id().raw()
        };
        state.shell.active_input = ActiveInput::Editor;
        state.shell.preview_active = false;
        state.shell.w6.tabs_ui.reveal_active_tab(Some(reopened_raw));
        state
            .shell
            .w6
            .tabs_ui
            .mru
            .commit_active(ScopeId::from_raw(reopened_raw + 1));
        return true;
    }
    false
}

/// Checks whether `raw_path` matches a synthetic Welcome/Untitled label with no file on disk.
fn is_virtual_tab_label(rel: &str, root: &Path) -> bool {
    if rel.is_empty() {
        return true;
    }
    if resolve_candidate_path(root, rel).is_file() {
        return false;
    }
    matches!(rel, "Welcome" | "welcome") || rel.starts_with("Untitled")
}

/// Resolves a workspace-relative or absolute path string against `root`.
fn resolve_candidate_path(root: &Path, raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    }
}

/// Returns whether any live registry view already displays the same path as `target_raw`.
fn is_path_already_open(controller: &KodeWorkbench, root: &Path, target_raw: &str) -> bool {
    let target_key = canonical_path_key(root, target_raw);
    controller.registry_view_ids().into_iter().any(|vid| {
        controller
            .display_path_for_view(vid)
            .is_some_and(|open| canonical_path_key(root, &open) == target_key)
    })
}

/// Normalizes slashes, strips `root` when absolute, and folds ASCII case on Windows.
fn canonical_path_key(root: &Path, raw: &str) -> String {
    let root_norm = root.to_string_lossy().replace('\\', "/");
    let raw_norm = raw.replace('\\', "/");
    let stripped = strip_root_prefix(&raw_norm, &root_norm);
    let trimmed = stripped.strip_prefix("./").unwrap_or(stripped);
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    }
}

fn strip_root_prefix<'a>(path: &'a str, root: &str) -> &'a str {
    let root_trimmed = root.trim_end_matches('/');
    if root_trimmed.is_empty() {
        return path;
    }
    if let Some(rest) = path.strip_prefix(root_trimmed) {
        return rest.strip_prefix('/').unwrap_or(rest);
    }
    if cfg!(windows)
        && path.len() > root_trimmed.len()
        && path
            .get(..root_trimmed.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(root_trimmed))
        && let Some(rest) = path.get(root_trimmed.len()..)
    {
        return rest.strip_prefix('/').unwrap_or(rest);
    }
    path
}
