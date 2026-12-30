// @author kongweiguang
#![deny(unsafe_code)]

//! Compact branch picker overlay for `Compare with Branch…` (Explorer, Editor, Command Palette).

use std::path::{Path, PathBuf};

use kode_core::i18n::ArgValue;
use kode_git::{DiffCompareMode, DiffViewLayout, GitCliRepo};
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, Size, SlotWriter};

use super::super::common::{RenderContext, key};
use super::context_menu::EditorContextAction;
use super::context_menu::{AnchorSlot, emit_anchored_popup, solve_anchor_point};
use crate::icons::KodeIcon;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::ActiveInput;

const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
const PICKER_WIDTH_PX: f32 = 340.0;
// Horizontal card chrome: 6px padding + 1px border on each side.
const PICKER_INNER_WIDTH_PX: f32 = PICKER_WIDTH_PX - 14.0;
const PICKER_MAX_VISIBLE_ROWS: usize = 12;
const PICKER_ROW_H_PX: f32 = 26.0;
const PICKER_HEADER_H_PX: f32 = 66.0;

/// One selectable local or remote branch belonging to the compared file's owning repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompareBranchItem {
    pub(crate) full_ref: String,
    pub(crate) label: String,
    pub(crate) is_local: bool,
    pub(crate) is_current: bool,
}

/// Presentation state for the compact `Compare with Branch…` overlay picker.
#[derive(Clone, Debug, Default)]
pub(crate) struct CompareBranchPickerState {
    pub(crate) open: bool,
    pub(crate) repo_root: PathBuf,
    pub(crate) repo_rel_path: String,
    pub(crate) display_path: String,
    pub(crate) query: String,
    pub(crate) selected_index: usize,
    pub(crate) branches: Vec<CompareBranchItem>,
    pub(crate) prev_input: Option<ActiveInput>,
}

impl CompareBranchPickerState {
    /// Returns visible branches matching `query` (case-insensitive substring match).
    #[must_use]
    pub(crate) fn filtered_branches(&self) -> Vec<(usize, &CompareBranchItem)> {
        let needle = self.query.trim().to_ascii_lowercase();
        self.branches
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                needle.is_empty()
                    || item.label.to_ascii_lowercase().contains(&needle)
                    || item.full_ref.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }

    /// Closes the picker, clears transient query state, and returns any saved previous focus.
    pub(crate) fn close(&mut self) -> Option<ActiveInput> {
        self.open = false;
        self.query.clear();
        self.selected_index = 0;
        self.branches.clear();
        self.prev_input.take()
    }

    /// Computes a fast `REGION_OVERLAY` invalidation hash covering all visible picker state.
    ///
    /// Returns `0` while closed so unrelated frames pay zero hashing cost.
    #[must_use]
    pub(crate) fn impact_hash(&self) -> u64 {
        if !self.open {
            return 0;
        }
        let mix = |mut h: u64, bytes: &[u8]| {
            for &b in bytes {
                h = h.rotate_left(5) ^ u64::from(b);
            }
            h
        };
        let mut h = 0xcbf2_9ce4_8422_2325_u64 ^ u64::from(self.open);
        h = mix(h, self.query.as_bytes());
        h = h.rotate_left(5) ^ (self.selected_index as u64);
        h = h.rotate_left(5) ^ (self.branches.len() as u64);
        mix(h.rotate_left(3), self.display_path.as_bytes())
    }
}

/// Shortens a full Git ref (`refs/heads/foo`, `refs/remotes/origin/foo`) for concise UI labels.
#[must_use]
pub(crate) fn short_branch_label(full_ref: &str) -> &str {
    full_ref
        .strip_prefix("refs/heads/")
        .or_else(|| full_ref.strip_prefix("refs/remotes/"))
        .or_else(|| full_ref.strip_prefix("refs/tags/"))
        .unwrap_or(full_ref)
}

/// Opens the compact branch picker for `workspace_rel_path`, resolving its owning repository.
pub(crate) fn open_for_path(state: &mut WorkbenchState, workspace_rel_path: &str) {
    state.shell.menu_bar.close();
    state.shell.close_popup();
    state.shell.w6.editor_context_menu = None;
    state.shell.w6.explorer_menu_target = None;
    state.shell.w6.explorer_menu_anchor = None;

    let resolved = state.controller.try_borrow_mut().ok().map(|mut c| {
        let ws_root = PathBuf::from(c.workspace_root_str());
        resolve_repo_target_and_branches(c.git_log_mut(), &ws_root, workspace_rel_path)
    });
    match resolved {
        Some(Ok((repo_root, repo_rel_path, display_path, branches))) => {
            let prev_input = match state.shell.active_input {
                ActiveInput::BranchFilter | ActiveInput::NewBranch => None,
                other => Some(other),
            };
            let picker = &mut state.shell.w6.compare_branch;
            picker.open = true;
            picker.repo_root = repo_root;
            picker.repo_rel_path = repo_rel_path;
            picker.display_path = display_path;
            picker.query.clear();
            picker.selected_index = 0;
            picker.branches = branches;
            picker.prev_input = prev_input;
        }
        Some(Err(err)) => {
            push_toast(state, ToastSeverity::Warning, &err);
        }
        None => {}
    }
}

/// Opens the branch picker for the currently active editor document, or warns if none is open.
pub(crate) fn open_for_active_file(state: &mut WorkbenchState) {
    let active_path = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.active_display_path());
    match active_path {
        Some(path) if !path.trim().is_empty() => open_for_path(state, &path),
        _ => {
            let msg = tr("git-compare-branch-no-active-file");
            push_toast(state, ToastSeverity::Warning, &msg);
        }
    }
}

/// Closes the picker and restores the input sink that was active before it opened.
pub(crate) fn dismiss(state: &mut WorkbenchState) {
    if let Some(prev) = state.shell.w6.compare_branch.close() {
        state.shell.active_input = prev;
    }
}

/// Handles keyboard navigation, filter editing, Enter confirm, and layered Escape dismissal.
pub(crate) fn handle_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    if !state.shell.w6.compare_branch.open {
        return false;
    }
    match virtual_key {
        VK_ESCAPE => {
            if !state.shell.w6.compare_branch.query.is_empty() {
                state.shell.w6.compare_branch.query.clear();
                state.shell.w6.compare_branch.selected_index = 0;
            } else {
                dismiss(state);
            }
            true
        }
        VK_BACK => {
            let changed = state.shell.w6.compare_branch.query.pop().is_some();
            state.shell.w6.compare_branch.selected_index = 0;
            changed
        }
        VK_UP => {
            move_selection(&mut state.shell.w6.compare_branch, -1);
            true
        }
        VK_DOWN => {
            move_selection(&mut state.shell.w6.compare_branch, 1);
            true
        }
        VK_RETURN => {
            let selected = {
                let picker = &state.shell.w6.compare_branch;
                let filtered = picker.filtered_branches();
                let idx = picker.selected_index.min(filtered.len().saturating_sub(1));
                filtered.get(idx).map(|(orig_idx, _)| *orig_idx)
            };
            if let Some(orig_idx) = selected {
                select_branch_index(state, orig_idx);
            }
            true
        }
        _ => false,
    }
}

/// Handles printable text input into the Compare with Branch search filter.
pub(crate) fn handle_text(state: &mut WorkbenchState, text: &str) -> bool {
    if !state.shell.w6.compare_branch.open {
        return false;
    }
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    state.shell.w6.compare_branch.query.push_str(&filtered);
    state.shell.w6.compare_branch.selected_index = 0;
    true
}

/// Opens Side-by-Side Diff comparing the selected branch blob (left) against the worktree file (right).
pub(crate) fn select_branch_index(state: &mut WorkbenchState, branch_index: usize) {
    let (repo_root, repo_rel_path, display_path, item) = {
        let picker = &state.shell.w6.compare_branch;
        if !picker.open {
            return;
        }
        let Some(item) = picker.branches.get(branch_index).cloned() else {
            return;
        };
        (
            picker.repo_root.clone(),
            picker.repo_rel_path.clone(),
            picker.display_path.clone(),
            item,
        )
    };
    dismiss(state);
    let result = state.controller.try_borrow_mut().ok().map(|mut c| {
        let repo = GitCliRepo::open(&repo_root).map_err(|e| e.to_string())?;
        c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
        c.git_log_mut().open_diff_path_in_repo(
            &repo,
            &repo_rel_path,
            None,
            DiffCompareMode::RefVsWorktree {
                git_ref: item.full_ref.clone(),
            },
        )?;
        c.sync_diff_active();
        Ok::<(), String>(())
    });
    match result {
        Some(Ok(())) => {
            let msg = tr_args(
                "git-compare-branch-opened",
                &[
                    ("path", ArgValue::Str(&display_path)),
                    ("branch", ArgValue::Str(&item.label)),
                ],
            );
            push_toast(state, ToastSeverity::Info, &msg);
        }
        Some(Err(err)) => {
            push_toast(state, ToastSeverity::Error, &err);
        }
        None => {}
    }
}

/// Emits the centered compact `Compare with Branch…` picker overlay when open.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let picker = &context.shell.w6.compare_branch;
    if !picker.open {
        return;
    }
    let filtered = picker.filtered_branches();
    let row_count = filtered.len().clamp(1, PICKER_MAX_VISIBLE_ROWS);
    let est_h = PICKER_HEADER_H_PX + row_count as f32 * PICKER_ROW_H_PX;
    let center_x = (context.viewport.width.0 - PICKER_WIDTH_PX).max(16.0) * 0.5;
    let anchor_y = (context.viewport.height.0 * 0.16).max(48.0);
    let offset = solve_anchor_point(
        kpui::prelude::Rect {
            origin: kpui::prelude::Point::new(
                kpui::prelude::Px(center_x),
                kpui::prelude::Px(anchor_y),
            ),
            size: Size::new(kpui::prelude::Px(0.0), kpui::prelude::Px(0.0)),
        },
        Size::new(kpui::prelude::Px(PICKER_WIDTH_PX), kpui::prelude::Px(est_h)),
        context.viewport,
        context.shell.scale_factor,
    );
    let scrim = key("kode/compare_branch/scrim");
    let card = key("kode/compare_branch/card");
    let slot = AnchorSlot::AnchoredCard {
        style: context.styles.shell.controls.popup_anchor_branch,
        offset,
    };
    let dismiss = context
        .routes
        .editor_context_action
        .bind(EditorContextAction::CompareBranchDismiss.encode());
    let title = tr("git-compare-branch-title");
    emit_anchored_popup(writer, context, scrim, card, slot, dismiss, |writer| {
        writer.a11y(SemanticRole::Menu, &title);
        emit_header(writer, context, card.child(1), card.child(2), &title, &picker.display_path, &picker.query);
        emit_branch_rows(writer, context, card.child(3), &filtered, picker.selected_index);
    });
}

fn emit_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    title_node: NodeKey,
    input_node: NodeKey,
    title: &str,
    display_path: &str,
    query: &str,
) {
    let placeholder = tr("git-compare-branch-placeholder");
    writer.begin_container(title_node, context.styles.shell.frame.fit_row);
    apply_width(writer, PICKER_INNER_WIDTH_PX);
    writer.icon_source(
        title_node.child(1),
        KodeIcon::GitBranch.source(),
        context.styles.text.accent,
    );
    writer.text_styled(title_node.child(2), context.styles.text.body, title);
    writer.begin_container(title_node.child(3), context.styles.shell.frame.spacer);
    writer.end();
    writer.text_styled(title_node.child(4), context.styles.text.dim, display_path);
    writer.end();
    writer.begin_container(input_node, context.styles.shell.dock.input);
    apply_size(writer, PICKER_INNER_WIDTH_PX, 26.0);
    writer.a11y(SemanticRole::TextBox, &placeholder);
    writer.icon_source(
        input_node.child(1),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    if query.is_empty() {
        writer.text_styled(input_node.child(2), context.styles.text.dim, &placeholder);
    } else {
        writer.text_styled(input_node.child(2), context.styles.text.body, query);
    }
    writer.end();
}

fn emit_branch_rows(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    filtered: &[(usize, &CompareBranchItem)],
    selected_index: usize,
) {
    if filtered.is_empty() {
        let empty = tr("git-compare-branch-empty");
        writer.text_styled(node.child(1), context.styles.text.dim, &empty);
        return;
    }
    let active_sel = selected_index.min(filtered.len() - 1);
    let scroll_start = active_sel
        .saturating_sub(PICKER_MAX_VISIBLE_ROWS.saturating_sub(1));
    let local_badge = tr("git-compare-branch-local");
    let remote_badge = tr("git-compare-branch-remote");
    for (vis_idx, (orig_idx, item)) in filtered
        .iter()
        .enumerate()
        .skip(scroll_start)
        .take(PICKER_MAX_VISIBLE_ROWS)
    {
        let row = node.child(10 + *orig_idx as u64);
        let style = if vis_idx == active_sel {
            context.styles.shell.dock.tree_row_selected
        } else {
            context.styles.shell.controls.menu_item
        };
        writer.begin_container(row, style);
        apply_size(writer, PICKER_INNER_WIDTH_PX, PICKER_ROW_H_PX);
        writer.on_click(
            context
                .routes
                .editor_context_action
                .bind(EditorContextAction::CompareBranchSelect(*orig_idx).encode()),
        );
        writer.a11y(SemanticRole::MenuItem, &item.label);
        let icon = if item.is_local {
            KodeIcon::GitBranch
        } else {
            KodeIcon::GitPull
        };
        let icon_style = if item.is_current {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        };
        writer.icon_source(row.child(1), icon.source(), icon_style);
        writer.text_styled(row.child(2), context.styles.text.body, &item.label);
        let badge = if item.is_local {
            local_badge.as_str()
        } else {
            remote_badge.as_str()
        };
        writer.begin_container(row.child(3), context.styles.shell.frame.spacer);
        writer.end();
        writer.text_styled(row.child(4), context.styles.text.dim, badge);
        writer.end();
    }
}

fn move_selection(picker: &mut CompareBranchPickerState, delta: isize) {
    let count = picker.filtered_branches().len();
    if count == 0 {
        picker.selected_index = 0;
        return;
    }
    picker.selected_index =
        (picker.selected_index.min(count - 1) as isize + delta).rem_euclid(count as isize) as usize;
}

fn resolve_repo_target_and_branches(
    git_log: &mut crate::workbench_app::controller::GitLogController,
    workspace_root: &Path,
    workspace_rel_path: &str,
) -> Result<(PathBuf, String, String, Vec<CompareBranchItem>), String> {
    let (owner_root, repo_rel) = git_log
        .resolve_repo_path_for_compare(workspace_root, workspace_rel_path)?;
    if repo_rel.is_empty() {
        return Err(tr("git-compare-branch-no-active-file"));
    }
    let repo = GitCliRepo::open(&owner_root).map_err(|e| e.to_string())?;
    let list = kode_git::commit_flow::list_branches(&repo).map_err(|e| e.to_string())?;
    let mut items = Vec::with_capacity(list.local().len() + list.remote().len());
    for entry in list.local() {
        items.push(CompareBranchItem {
            full_ref: entry.full_ref().to_owned(),
            label: entry.name().to_owned(),
            is_local: true,
            is_current: entry.is_current(),
        });
    }
    for entry in list.remote() {
        items.push(CompareBranchItem {
            full_ref: entry.full_ref().to_owned(),
            label: entry.name().to_owned(),
            is_local: false,
            is_current: false,
        });
    }
    Ok((owner_root, repo_rel.clone(), repo_rel, items))
}

fn push_toast(state: &mut WorkbenchState, severity: ToastSeverity, msg: &str) {
    state.shell.notifications.push_bridged_notice(
        severity,
        msg,
        "Git",
        crate::workbench_app::messages::feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(msg.to_owned());
}

fn apply_width(writer: &mut SlotWriter, width_px: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(width_px, 0.0, 0.0, 0.0, LayoutOverrideFlags::FIXED_W) {
        writer.set_layout_override(ov);
    }
}

fn apply_size(writer: &mut SlotWriter, width_px: f32, height_px: f32) {
    if let Ok(ov) = LayoutOverride::new_checked(
        width_px,
        height_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}

#[cfg(test)]
#[path = "compare_branch_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "compare_branch_runtime_tests.rs"]
mod runtime_tests;
