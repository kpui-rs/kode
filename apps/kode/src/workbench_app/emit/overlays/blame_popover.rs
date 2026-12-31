// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored interactive Git Blame commit popover with metadata header and three live actions:
//! `Show Commit in Git Log`, `Copy Revision Number`, and `Show Diff`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use kode_git::{BlameLineInfo, DiffCompareMode, DiffViewLayout, GitCliRepo};
use kpui::kit::{Anchored, DEFAULT_POPOVER_MARGIN_PX, PopoverAnchorRect, clamp_popover_origin, mark_overlay_scrim_a11y};
use kpui::platform::PlatformCommand;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};
use super::context_menu::status_bar_safe_viewport;
use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_log::reveal::{is_committed_oid, reveal_commit_oid_in_active_repo_or_path, short_commit_oid};
use crate::workbench_app::emit::common::{RenderContext, command_action};
use crate::workbench_app::emit::editor::blame_gutter::{BLAME_GUTTER_WIDTH_PX, BLAME_REVEAL_LINE_BASE, format_iso_date, hit_test_blame_cell_rect, lookup_blame_line};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::feedback::current_epoch_ms;
use crate::workbench_app::messages::{Command, WorkbenchState};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::ShellState;
/// Base payload routed through `gutter_popup_op` when opening/toggling a blame row popover via `on_click` / UIA `Invoke`.
pub(crate) const BLAME_OPEN_LINE_BASE: u64 = 500_000;
/// Tracks the 1-based blame line already toggled on `PointerDown` so `PointerUp` `on_click` never double-toggles.
static SUPPRESSED_BLAME_CLICK_LINE: AtomicU64 = AtomicU64::new(0);
/// Encodes a 1-based blame row open/toggle action payload strictly below `BLAME_REVEAL_LINE_BASE`.
pub(crate) const fn blame_open_op(line_number: u64) -> Option<u64> {
    let max_line = BLAME_REVEAL_LINE_BASE - BLAME_OPEN_LINE_BASE;
    if line_number >= 1 && line_number < max_line { Some(BLAME_OPEN_LINE_BASE + line_number) } else { None }
}
/// Records a 1-based blame line already handled on `PointerDown` (pass `0` to clear).
pub(crate) fn record_pointer_down_handled_line(line_number: u64) {
    SUPPRESSED_BLAME_CLICK_LINE.store(line_number, Ordering::Relaxed);
}
fn take_pointer_down_handled_line() -> Option<u64> {
    let line = SUPPRESSED_BLAME_CLICK_LINE.swap(0, Ordering::Relaxed);
    (line >= 1).then_some(line)
}

/// Stable semantic key for the click-outside scrim covering the workbench viewport.
pub(crate) const BLAME_POPOVER_SCRIM_KEY: NodeKey =
    NodeKey::from_str("kode/editor/blame-popover/scrim");
/// Stable semantic key for the anchored blame commit details popover card.
pub(crate) const BLAME_POPOVER_CARD_KEY: NodeKey =
    NodeKey::from_str("kode/editor/blame-popover/card");
/// Logical width sized to display a full 40-char SHA-1 OID cleanly without wrapping.
pub(crate) const BLAME_POPOVER_WIDTH_PX: f32 = 352.0;
/// Estimated popover height used for viewport clamping when rendering a committed revision.
pub(crate) const BLAME_POPOVER_HEIGHT_COMMITTED_PX: f32 = 160.0;
/// Estimated popover height used for viewport clamping when rendering an uncommitted line.
pub(crate) const BLAME_POPOVER_HEIGHT_UNCOMMITTED_PX: f32 = 142.0;

/// Payload range routed cleanly through `context.routes.w10.gutter_popup_op`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u64)]
pub(crate) enum BlamePopoverAction {
    Dismiss = 2_100,
    ShowCommitInGitLog = 2_101,
    CopyRevisionNumber = 2_102,
    ShowDiff = 2_103,
}

impl BlamePopoverAction {
    /// Encodes one blame popover action as a `gutter_popup_op` route payload.
    pub(crate) const fn raw(self) -> u64 {
        self as u64
    }

    /// Decodes a `gutter_popup_op` payload into a blame popover action when in `2100..=2103`.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            2_100 => Some(Self::Dismiss),
            2_101 => Some(Self::ShowCommitInGitLog),
            2_102 => Some(Self::CopyRevisionNumber),
            2_103 => Some(Self::ShowDiff),
            _ => None,
        }
    }
}

/// Snapshot captured when the user clicks a blame gutter annotation cell.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BlamePopoverState {
    pub(crate) line_number: u64,
    pub(crate) anchor_rect: Rect<Px>,
    pub(crate) repo_root: Option<PathBuf>,
    pub(crate) repo_rel_path: String,
    pub(crate) display_path: String,
    pub(crate) info: BlameLineInfo,
}

impl BlamePopoverState {
    /// Returns the logical card height matching whether this line is committed or uncommitted.
    #[must_use]
    pub(crate) fn card_height_px(&self) -> f32 {
        if self.info.is_uncommitted() {
            BLAME_POPOVER_HEIGHT_UNCOMMITTED_PX
        } else {
            BLAME_POPOVER_HEIGHT_COMMITTED_PX
        }
    }
}

/// Opens the anchored blame popover for `popover` and clears any active hover tooltip.
pub(crate) fn open_blame_popover(state: &mut WorkbenchState, popover: BlamePopoverState) {
    state.shell.w6.editor_context_menu = None;
    state.shell.w6.git_gutter_sync.set_gutter_menu(None);
    state.w10.tooltip.dismiss();
    state.shell.close_popup();
    state
        .shell
        .w6
        .git_gutter_sync
        .set_blame_popover(Some(popover));
}

/// Closes the blame popover and reports whether it was open.
pub(crate) fn close_blame_popover(state: &mut WorkbenchState) -> bool {
    let had = state.shell.w6.git_gutter_sync.blame_popover().is_some();
    if had {
        state.shell.w6.git_gutter_sync.set_blame_popover(None);
    }
    had
}

/// Returns `true` when the blame commit popover is currently open.
#[must_use]
pub(crate) fn is_blame_popover_open(state: &WorkbenchState) -> bool {
    state.shell.w6.git_gutter_sync.blame_popover().is_some()
}

/// Returns the active blame popover line number when open.
#[must_use]
pub(crate) fn current_blame_popover_line(state: &WorkbenchState) -> Option<u64> {
    state
        .shell
        .w6
        .git_gutter_sync
        .blame_popover()
        .map(|p| p.line_number)
}

/// Toggles closed when clicking the same line again; otherwise opens or switches to `popover`.
///
/// Returns `true` if opened/switched, `false` if toggled closed.
pub(crate) fn toggle_or_switch_blame_popover(
    state: &mut WorkbenchState,
    popover: BlamePopoverState,
) -> bool {
    if current_blame_popover_line(state) == Some(popover.line_number) {
        let _ = close_blame_popover(state);
        false
    } else {
        open_blame_popover(state, popover);
        true
    }
}

/// Returns `true` when a primary press lands inside the open blame popover card so pointer-up
/// dispatches the clicked `MenuItem` `on_click` route before dismissal.
#[must_use]
pub(crate) fn keep_open_on_primary_down(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> bool {
    if !is_blame_popover_open(state) {
        return false;
    }
    let card_key = LocalNodeKey::semantic(BLAME_POPOVER_CARD_KEY);
    if ctx.node_bounds(card_key).is_some_and(|r| {
        pos.x.0 >= r.origin.x.0
            && pos.x.0 < r.origin.x.0 + r.size.width.0
            && pos.y.0 >= r.origin.y.0
            && pos.y.0 < r.origin.y.0 + r.size.height.0
    }) {
        return true;
    }
    ctx.hit_test(pos).is_some_and(|hit| {
        hit.local_key() == card_key || ctx.ancestors(hit).any(|a| a.local_key() == card_key)
    })
}

/// Closes the blame popover on outside primary-down unless the pointer targets a blame cell
/// (which lets `try_handle_blame_primary_click` perform re-click toggle or line switching).
pub(crate) fn handle_outside_primary_down(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pos: Point<Px>,
) -> bool {
    if !is_blame_popover_open(state) {
        return false;
    }
    if hit_test_blame_cell_rect(state, ctx, pos).is_some() {
        return false;
    }
    close_blame_popover(state)
}

/// Computes an `O(1)` overlay-region signature for the open blame commit popover.
#[must_use]
pub(crate) fn blame_popover_impact_hash(shell: &ShellState) -> u64 {
    let Some(pop) = shell.w6.git_gutter_sync.blame_popover() else {
        return 0;
    };
    let mut h = 0xcbf2_9ce4_8422_2325_u64 ^ pop.line_number;
    h = h.rotate_left(7) ^ u64::from(pop.anchor_rect.origin.x.0.to_bits());
    h = h.rotate_left(11) ^ u64::from(pop.anchor_rect.origin.y.0.to_bits());
    h = h.rotate_left(13) ^ u64::from(pop.anchor_rect.size.width.0.to_bits());
    h = h.rotate_left(17) ^ u64::from(pop.anchor_rect.size.height.0.to_bits());
    for &b in pop.info.oid.as_str().as_bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3_u64);
    }
    for &b in pop.display_path.as_bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3_u64);
    }
    if h == 0 { 1 } else { h }
}

/// Computes a viewport-clamped origin beside the clicked blame cell and above the status bar.
#[must_use]
pub(crate) fn clamp_blame_popover_origin(
    anchor_rect: Rect<Px>,
    content_size: Size<Px>,
    viewport: Size<Px>,
) -> Point<Px> {
    let safe_vp = status_bar_safe_viewport(viewport);
    let safe_anchor = if anchor_rect.origin.x.0.is_finite()
        && anchor_rect.origin.y.0.is_finite()
        && anchor_rect.size.width.0.is_finite()
        && anchor_rect.size.height.0.is_finite()
    {
        // Anchor beside the right edge of the blame column so sibling blame rows remain clickable.
        Rect::from_xywh(
            anchor_rect.origin.x.0 + anchor_rect.size.width.0 + 4.0,
            anchor_rect.origin.y.0,
            0.0,
            0.0,
        )
    } else {
        Rect::from_xywh(48.0, 48.0, 1.0, 1.0)
    };
    PopoverAnchorRect::from_rect(safe_anchor)
        .and_then(|a| clamp_popover_origin(a, content_size, safe_vp, Px(DEFAULT_POPOVER_MARGIN_PX)))
        .map_or_else(
            || Point::new(Px(DEFAULT_POPOVER_MARGIN_PX), Px(DEFAULT_POPOVER_MARGIN_PX)),
            |placement| placement.origin(),
        )
}

/// Handles `gutter_popup_op` payloads owned by the blame commit popover (`2100..=2103` and `BLAME_OPEN_LINE_BASE..BLAME_REVEAL_LINE_BASE`).
pub(crate) fn try_reduce_blame_popover_op(state: &mut WorkbenchState, op: u64) -> bool {
    if (BLAME_OPEN_LINE_BASE..BLAME_REVEAL_LINE_BASE).contains(&op) {
        let line_number = op - BLAME_OPEN_LINE_BASE;
        if take_pointer_down_handled_line() == Some(line_number) { return true; }
        if !state.shell.w6.blame_visible { return true; }
        let Some(target) = crate::workbench_app::emit::editor::blame_ui::resolve_active_blame_target(state) else { return true; };
        if !state.shell.w6.git_gutter_sync.blame_matches_active(&target.display_path) { return true; }
        let Some((_, info, _)) = lookup_blame_line(&state.shell.w6.blame_lines, line_number) else { return true; };
        let anchor_rect = Rect::from_xywh(48.0, 96.0 + (line_number.saturating_sub(1) as f32) * 20.0, BLAME_GUTTER_WIDTH_PX, 20.0);
        let popover = BlamePopoverState { line_number, anchor_rect, repo_root: Some(target.repo_root), repo_rel_path: target.repo_rel_path, display_path: target.display_path, info: info.clone() };
        let _ = toggle_or_switch_blame_popover(state, popover);
        return true;
    }
    let Some(action) = BlamePopoverAction::from_raw(op) else { return false; };
    record_pointer_down_handled_line(0);
    let snapshot = state.shell.w6.git_gutter_sync.blame_popover();
    state.shell.w6.git_gutter_sync.set_blame_popover(None);
    let Some(pop) = snapshot else {
        return true;
    };
    match action {
        BlamePopoverAction::Dismiss => {}
        BlamePopoverAction::ShowCommitInGitLog => run_show_commit_in_git_log(state, &pop),
        BlamePopoverAction::CopyRevisionNumber => run_copy_revision_number(state, &pop),
        BlamePopoverAction::ShowDiff => run_show_diff(state, &pop),
    }
    true
}

fn push_toast(state: &mut WorkbenchState, severity: ToastSeverity, message: &str) {
    state
        .shell
        .notifications
        .push_bridged_notice(severity, message, "Git", current_epoch_ms());
    state.shell.notice = Some(message.to_owned());
}

fn run_show_commit_in_git_log(state: &mut WorkbenchState, pop: &BlamePopoverState) {
    let oid = pop.info.oid.as_str();
    if pop.info.is_uncommitted() || !is_committed_oid(oid) {
        let msg = tr("git-blame-commit-unavailable");
        push_toast(state, ToastSeverity::Error, &msg);
        return;
    }
    reveal_commit_oid_in_active_repo_or_path(
        state,
        pop.repo_root.as_deref(),
        &pop.display_path,
        oid,
    );
}

fn run_copy_revision_number(state: &mut WorkbenchState, pop: &BlamePopoverState) {
    let oid = pop.info.oid.as_str();
    if pop.info.is_uncommitted() || !is_committed_oid(oid) {
        let msg = tr("git-blame-commit-unavailable");
        push_toast(state, ToastSeverity::Error, &msg);
        return;
    }
    let short = short_commit_oid(oid).to_owned();
    state.pending_commands.push(PlatformCommand::SetClipboardText {
        text: oid.to_owned(),
    });
    let msg = tr_args(
        "git-blame-copied-revision",
        &[("short", kode_core::i18n::ArgValue::Str(&short))],
    );
    push_toast(state, ToastSeverity::Success, &msg);
}

fn run_show_diff(state: &mut WorkbenchState, pop: &BlamePopoverState) {
    let oid = pop.info.oid.as_str();
    if pop.info.is_uncommitted() || !is_committed_oid(oid) {
        let msg = tr("git-blame-commit-unavailable");
        push_toast(state, ToastSeverity::Error, &msg);
        return;
    }
    let Some(repo_root) = pop.repo_root.as_ref() else {
        let msg = tr("git-blame-not-in-repo");
        push_toast(state, ToastSeverity::Error, &msg);
        return;
    };
    let result = open_commit_file_diff(state, repo_root, &pop.repo_rel_path, oid);
    if let Err(err) = result {
        push_toast(state, ToastSeverity::Error, &err);
    }
}

fn open_commit_file_diff(
    state: &mut WorkbenchState,
    repo_root: &std::path::Path,
    repo_rel_path: &str,
    oid: &str,
) -> Result<(), String> {
    let repo = GitCliRepo::open(repo_root).map_err(|_| tr("git-blame-diff-unavailable"))?;
    let commit = kode_git::parse_commit_oid(&oid.to_ascii_lowercase())
        .map_err(|_| tr("git-blame-diff-unavailable"))?;
    let parent = kode_git::resolve_commit_first_parent(&repo, oid)
        .map_err(|err| format!("{}: {err}", tr("git-blame-diff-unavailable")))?;
    let mut controller = state
        .controller
        .try_borrow_mut()
        .map_err(|_| tr("dialog-lsp-controller-busy"))?;
    controller.git_log_mut().open_diff_path_in_repo(
        &repo,
        repo_rel_path,
        None,
        DiffCompareMode::CommitVsParent { commit, parent },
    )?;
    controller
        .git_log_mut()
        .set_diff_layout(DiffViewLayout::SideBySide);
    Ok(())
}

/// Emits the anchored blame commit popover overlay when open.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(pop) = context.shell.w6.git_gutter_sync.blame_popover() else {
        return;
    };
    let card_h = pop.card_height_px();
    let origin = clamp_blame_popover_origin(
        pop.anchor_rect,
        Size::new(Px(BLAME_POPOVER_WIDTH_PX), Px(card_h)),
        context.viewport,
    );
    let route = context.routes.w10.gutter_popup_op;
    let dismiss_label = tr("common-settings-sc-dismiss");
    let menu_label = tr("git-blame-popover-a11y");
    let uncommitted = pop.info.is_uncommitted();

    writer.begin_container(BLAME_POPOVER_SCRIM_KEY, context.styles.shell.controls.popup_scrim);
    mark_overlay_scrim_a11y(writer, &dismiss_label);
    writer.on_click(route.bind(BlamePopoverAction::Dismiss.raw()));

    writer.begin_container(BLAME_POPOVER_CARD_KEY, context.styles.shell.preview.toc_floating);
    let _ = Anchored::apply_fixed_width(writer, origin.x.0, origin.y.0, BLAME_POPOVER_WIDTH_PX);
    writer.a11y(SemanticRole::Menu, &menu_label);
    writer.on_click(command_action(context, Command::Noop));

    emit_metadata_header(writer, context, &pop, uncommitted);

    writer.begin_container(
        BLAME_POPOVER_CARD_KEY.child(9),
        context.styles.shell.controls.menu_separator,
    );
    writer.end();

    let actions = [
        (10_u64, BlamePopoverAction::ShowCommitInGitLog, KodeIcon::GitLog, tr("git-gutter-menu-show-commit")),
        (11_u64, BlamePopoverAction::CopyRevisionNumber, KodeIcon::CopyPath, tr("git-blame-action-copy-revision")),
        (12_u64, BlamePopoverAction::ShowDiff, KodeIcon::File, tr("git-blame-action-show-diff")),
    ];
    for (slot, action, icon, label) in actions {
        emit_action_row(writer, context, BLAME_POPOVER_CARD_KEY.child(slot), route, action, icon, &label, !uncommitted);
    }

    writer.end();
    writer.end();
}

fn emit_metadata_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    pop: &BlamePopoverState,
    uncommitted: bool,
) {
    let summary = if uncommitted {
        tr("git-blame-uncommitted-summary")
    } else {
        let s = pop.info.summary.trim();
        if s.is_empty() {
            short_commit_oid(pop.info.oid.as_str()).to_owned()
        } else {
            s.to_owned()
        }
    };
    writer.text_styled(BLAME_POPOVER_CARD_KEY.child(1), context.styles.text.title, &summary);

    let meta = if uncommitted {
        tr("git-blame-popover-uncommitted-author")
    } else {
        let short = short_commit_oid(pop.info.oid.as_str());
        let author = pop.info.author.trim();
        let date = format_iso_date(pop.info.author_time_secs);
        format!("{author} · {date} · {short}")
    };
    writer.text_styled(BLAME_POPOVER_CARD_KEY.child(2), context.styles.text.status, &meta);

    if !uncommitted {
        writer.text_styled(
            BLAME_POPOVER_CARD_KEY.child(3),
            context.styles.text.dim,
            pop.info.oid.as_str(),
        );
    }
}

#[allow(clippy::too_many_arguments, reason = "Direct slot emission without extra wrapper struct")]
fn emit_action_row(
    writer: &mut SlotWriter, context: &RenderContext<'_>, row: NodeKey,
    route: kpui::prelude::Route<u64>, action: BlamePopoverAction,
    icon: KodeIcon, label: &str, enabled: bool,
) {
    let fg = if enabled { context.styles.text.body } else { context.styles.text.dim };
    let icon_fg = if enabled { context.styles.text.muted } else { context.styles.text.dim };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    writer.a11y(SemanticRole::MenuItem, label);
    if enabled {
        writer.on_click(route.bind(action.raw()));
    } else {
        writer.a11y_value("disabled");
        writer.set_disabled(true);
        writer.on_click(command_action(context, Command::Noop));
    }
    writer.icon_source(row.child(1), icon.source(), icon_fg);
    writer.text_styled(row.child(2), fg, label);
    writer.end();
}

#[cfg(test)]
#[path = "blame_popover_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "blame_popover_live_tests.rs"]
mod live_tests;
