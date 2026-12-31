// @author kongweiguang
#![deny(unsafe_code)]

//! Right-click editor gutter context menu (`Annotate with Git Blame`, `Close Annotations`,
//! `Show Commit in Git Log`, `Copy Commit Hash`, `Toggle Line Numbers`, `Copy Line Reference`).

use kpui::kit::{Anchored, ContextMenuPopup, DEFAULT_POPOVER_MARGIN_PX, MenuEntry};
use kpui::platform::PlatformCommand;
use kpui::prelude::{NodeKey, Point, Px, Rect, SemanticRole, Size, SlotWriter};
use kpui::render::IconSource;

use super::context_menu::{clamp_menu_placement, estimate_menu_height, status_bar_safe_viewport};

use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, command_action, key, spacer};
use crate::workbench_app::emit::editor::blame_gutter::{BLAME_REVEAL_LINE_BASE, lookup_blame_line};
use crate::workbench_app::emit::editor::gutter_diff::{
    GutterContextMenuState, active_repo_rel_path, set_blame_visible,
};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::{Command, WorkbenchState};

/// Stable semantic keys for click-outside scrim and the floating gutter context menu card.
pub(crate) const GUTTER_MENU_SCRIM_KEY: NodeKey = NodeKey::from_str("kode/editor/gutter-menu/scrim");
pub(crate) const GUTTER_MENU_CARD_KEY: NodeKey = NodeKey::from_str("kode/editor/gutter-menu/card");
/// Logical width reserved when viewport-clamping the compact gutter menu.
const GUTTER_MENU_WIDTH_PX: f32 = 248.0;
fn gutter_menu_height_px(blame_visible: bool) -> f32 {
    if blame_visible { estimate_menu_height(5, 2) } else { estimate_menu_height(3, 1) }
}

/// Payload range routed cleanly through existing `context.routes.w10.gutter_popup_op`.
#[cfg(test)]
pub(crate) const GUTTER_MENU_OP_BASE: u64 = 2_000;

/// Actions exposed by the editor gutter right-click context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u64)]
pub(crate) enum GutterMenuAction {
    Dismiss = 2_000,
    AnnotateWithBlame = 2_001,
    CloseAnnotations = 2_002,
    ShowCommitInGitLog = 2_003,
    CopyCommitHash = 2_004,
    ToggleLineNumbers = 2_005,
    CopyLineReference = 2_006,
}

impl GutterMenuAction {
    /// Encodes one gutter menu action as a `gutter_popup_op` route payload.
    pub(crate) const fn raw(self) -> u64 {
        self as u64
    }

    /// Decodes a `gutter_popup_op` payload into a gutter menu action when in `2000..=2006`.
    pub(crate) const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            2_000 => Some(Self::Dismiss),
            2_001 => Some(Self::AnnotateWithBlame),
            2_002 => Some(Self::CloseAnnotations),
            2_003 => Some(Self::ShowCommitInGitLog),
            2_004 => Some(Self::CopyCommitHash),
            2_005 => Some(Self::ToggleLineNumbers),
            2_006 => Some(Self::CopyLineReference),
            _ => None,
        }
    }

    fn label(self) -> String {
        tr(match self {
            Self::Dismiss => "common-close",
            Self::AnnotateWithBlame => "git-gutter-menu-annotate",
            Self::CloseAnnotations => "git-gutter-menu-close-annotations",
            Self::ShowCommitInGitLog => "git-gutter-menu-show-commit",
            Self::CopyCommitHash => "git-gutter-menu-copy-commit-hash",
            Self::ToggleLineNumbers => "git-gutter-menu-toggle-line-numbers",
            Self::CopyLineReference => "git-gutter-menu-copy-line-ref",
        })
    }

    const fn shortcut(self) -> &'static str {
        match self {
            Self::AnnotateWithBlame | Self::CloseAnnotations => "Ctrl+Alt+Shift+A",
            _ => "",
        }
    }

    const fn icon_source(self) -> IconSource {
        match self {
            Self::AnnotateWithBlame => KodeIcon::GitLog.source(),
            Self::CloseAnnotations | Self::Dismiss => KodeIcon::Close.source(),
            Self::ShowCommitInGitLog => KodeIcon::GitLog.source(),
            Self::CopyCommitHash | Self::CopyLineReference => KodeIcon::CopyPath.source(),
            Self::ToggleLineNumbers => KodeIcon::File.source(),
        }
    }
}

/// Opens the compact editor gutter context menu anchored at cursor coordinates.
pub(crate) fn open_gutter_menu(state: &mut WorkbenchState, line_number: u64, anchor_pos: (f32, f32)) {
    let commit_oid = committed_oid_for_line(state, line_number);
    state.shell.dismiss_other_overlays_except(
        crate::workbench_app::shell_state::BlockingOverlayKind::GutterMenu,
    );
    state.shell.w6.git_gutter_sync.set_gutter_menu(Some(GutterContextMenuState {
        line_number: line_number.max(1),
        anchor_pos,
        commit_oid,
    }));
}

/// Closes the gutter context menu and reports whether it was open.
pub(crate) fn close_gutter_menu(state: &mut WorkbenchState) -> bool {
    let had = state.shell.w6.git_gutter_sync.gutter_menu().is_some();
    state.shell.w6.git_gutter_sync.set_gutter_menu(None);
    had
}

/// Returns `true` when the gutter context menu is currently open.
#[must_use]
pub(crate) fn is_gutter_menu_open(state: &WorkbenchState) -> bool {
    state.shell.w6.git_gutter_sync.gutter_menu().is_some()
}

/// Returns `true` when a primary press lands inside the open gutter menu card so the card
/// stays mounted until pointer-up dispatches its `MenuItem` `on_click` route.
#[must_use]
pub(crate) fn keep_open_on_primary_down(
    state: &WorkbenchState,
    ctx: &kpui::prelude::EventCtx<'_>,
    pos: Point<Px>,
) -> bool {
    if !is_gutter_menu_open(state) {
        return false;
    }
    let card_key = kpui::prelude::LocalNodeKey::semantic(GUTTER_MENU_CARD_KEY);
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

/// Computes an `O(1)` overlay-region signature for the external `GutterContextMenuState`.
#[must_use]
pub(crate) fn gutter_menu_impact_hash(shell: &crate::workbench_app::shell_state::ShellState) -> u64 {
    let Some(menu) = shell.w6.git_gutter_sync.gutter_menu() else {
        return 0;
    };
    let mut h = 0xcbf2_9ce4_8422_2325_u64 ^ 1;
    h = h.rotate_left(7) ^ menu.line_number;
    h = h.rotate_left(13) ^ u64::from(menu.anchor_pos.0.to_bits());
    h = h.rotate_left(17) ^ u64::from(menu.anchor_pos.1.to_bits());
    h ^= u64::from(shell.w6.blame_visible) << 31;
    if let Some(oid) = menu.commit_oid.as_deref() {
        for &b in oid.as_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3_u64);
        }
    }
    if h == 0 { 1 } else { h }
}

/// Handles `gutter_popup_op` codes owned by the gutter menu or blame row click.
///
/// Returns `true` when `op` belonged to this module (`2000..=2006` or `>= BLAME_REVEAL_LINE_BASE`).
pub(crate) fn try_reduce_gutter_menu_op(state: &mut WorkbenchState, op: u64) -> bool {
    if super::blame_popover::try_reduce_blame_popover_op(state, op) {
        return true;
    }
    if op >= BLAME_REVEAL_LINE_BASE {
        let line_number = op - BLAME_REVEAL_LINE_BASE;
        if let Some(oid) = committed_oid_for_line(state, line_number) {
            crate::workbench_app::controller::git_log::reveal::reveal_active_file_commit_in_git_log(
                state, &oid,
            );
        } else {
            state.shell.notice = Some(tr("git-blame-commit-unavailable"));
        }
        return true;
    }
    let Some(action) = GutterMenuAction::from_raw(op) else {
        return false;
    };
    let menu = state.shell.w6.git_gutter_sync.gutter_menu();
    state.shell.w6.git_gutter_sync.set_gutter_menu(None);
    match action {
        GutterMenuAction::Dismiss => {}
        GutterMenuAction::AnnotateWithBlame => {
            if active_repo_rel_path(state).is_none() {
                state.shell.notice = Some(tr("git-blame-not-in-repo"));
            } else {
                set_blame_visible(state, true);
            }
        }
        GutterMenuAction::CloseAnnotations => set_blame_visible(state, false),
        GutterMenuAction::ShowCommitInGitLog => {
            let oid = menu
                .as_ref()
                .and_then(|m| m.commit_oid.clone().or_else(|| committed_oid_for_line(state, m.line_number)));
            if let Some(oid) = oid {
                crate::workbench_app::controller::git_log::reveal::reveal_active_file_commit_in_git_log(
                    state, &oid,
                );
            } else {
                state.shell.notice = Some(tr("git-blame-commit-unavailable"));
            }
        }
        GutterMenuAction::CopyCommitHash => {
            let oid = menu
                .as_ref()
                .and_then(|m| m.commit_oid.clone().or_else(|| committed_oid_for_line(state, m.line_number)));
            if let Some(oid) = oid {
                let short = crate::workbench_app::controller::git_log::reveal::short_commit_oid(&oid).to_owned();
                state.pending_commands.push(PlatformCommand::SetClipboardText { text: oid });
                state.shell.notice = Some(tr_args(
                    "git-blame-copied-hash",
                    &[("short", kode_core::i18n::ArgValue::Str(&short))],
                ));
            } else {
                state.shell.notice = Some(tr("git-blame-commit-unavailable"));
            }
        }
        GutterMenuAction::ToggleLineNumbers => {
            state.shell.settings.line_numbers = !state.shell.settings.line_numbers;
        }
        GutterMenuAction::CopyLineReference => {
            let line = menu.map_or(1, |m| m.line_number);
            let rel = active_repo_rel_path(state)
                .map(|(_, p)| p)
                .or_else(|| state.controller.try_borrow().ok().and_then(|c| c.active_display_path()))
                .unwrap_or_default();
            if !rel.is_empty() {
                let reference = format!("{rel}:{line}");
                state.pending_commands.push(PlatformCommand::SetClipboardText { text: reference.clone() });
                state.shell.notice = Some(tr_args(
                    "git-blame-copied-line-ref",
                    &[("reference", kode_core::i18n::ArgValue::Str(&reference))],
                ));
            }
        }
    }
    true
}

/// Read-only context determining which gutter menu entries are shown and enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GutterMenuContext {
    pub(crate) blame_visible: bool,
    pub(crate) has_active_doc: bool,
    pub(crate) has_committed_oid: bool,
}

/// Builds the declarative `ContextMenuPopup` for the current blame visibility and clicked line.
#[must_use]
pub(crate) fn build_gutter_menu_popup(ctx: GutterMenuContext) -> ContextMenuPopup {
    let mut entries = Vec::with_capacity(8);
    if !ctx.blame_visible {
        entries.push(
            MenuEntry::item(
                GutterMenuAction::AnnotateWithBlame.raw(),
                GutterMenuAction::AnnotateWithBlame.label(),
            )
            .with_enabled(ctx.has_active_doc)
            .with_shortcut(GutterMenuAction::AnnotateWithBlame.shortcut()),
        );
    } else {
        entries.push(
            MenuEntry::item(
                GutterMenuAction::CloseAnnotations.raw(),
                GutterMenuAction::CloseAnnotations.label(),
            )
            .with_enabled(true)
            .with_shortcut(GutterMenuAction::CloseAnnotations.shortcut()),
        );
        entries.push(MenuEntry::separator());
        entries.push(
            MenuEntry::item(
                GutterMenuAction::ShowCommitInGitLog.raw(),
                GutterMenuAction::ShowCommitInGitLog.label(),
            )
            .with_enabled(ctx.has_committed_oid),
        );
        entries.push(
            MenuEntry::item(
                GutterMenuAction::CopyCommitHash.raw(),
                GutterMenuAction::CopyCommitHash.label(),
            )
            .with_enabled(ctx.has_committed_oid),
        );
    }
    entries.push(MenuEntry::separator());
    entries.push(
        MenuEntry::item(
            GutterMenuAction::ToggleLineNumbers.raw(),
            GutterMenuAction::ToggleLineNumbers.label(),
        )
        .with_enabled(true),
    );
    entries.push(
        MenuEntry::item(
            GutterMenuAction::CopyLineReference.raw(),
            GutterMenuAction::CopyLineReference.label(),
        )
        .with_enabled(ctx.has_active_doc),
    );
    ContextMenuPopup::new(entries).with_a11y_name("Editor Gutter Context Menu")
}

/// Emits the compact gutter right-click context menu overlay when open.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(menu_state) = context.shell.w6.git_gutter_sync.gutter_menu() else {
        return;
    };
    let blame_visible = context.shell.w6.blame_visible;
    let has_active_doc = context.view.has_active_document
        || context.view.editor_total_lines > 0
        || context.view.tabs.iter().any(|t| t.active);
    let popup = build_gutter_menu_popup(GutterMenuContext {
        blame_visible,
        has_active_doc,
        has_committed_oid: menu_state.commit_oid.is_some(),
    });
    let origin = clamp_gutter_menu_origin(
        menu_state.anchor_pos,
        gutter_menu_height_px(blame_visible),
        context.viewport,
    );
    let route = context.routes.w10.gutter_popup_op;

    writer.begin_container(GUTTER_MENU_SCRIM_KEY, context.styles.shell.controls.popup_scrim);
    super::mark_scrim_a11y(writer);
    writer.on_click(route.bind(GutterMenuAction::Dismiss.raw()));
    writer.begin_container(GUTTER_MENU_CARD_KEY, context.styles.shell.controls.menu);
    writer.a11y(SemanticRole::Menu, popup.a11y_name());
    Anchored::apply_offset(writer, origin.x.0, origin.y.0);
    writer.on_click(command_action(context, Command::Noop));
    for (idx, entry) in popup.entries().iter().enumerate() {
        match entry {
            MenuEntry::Separator => {
                writer.begin_container(
                    key("kode/editor/gutter-menu/sep").child(idx as u64),
                    context.styles.shell.controls.menu_separator,
                );
                writer.end();
            }
            MenuEntry::Item { .. } => {
                emit_menu_row(writer, context, route, idx as u64, entry);
            }
            _ => {}
        }
    }
    writer.end();
    writer.end();
}

fn emit_menu_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    route: kpui::prelude::Route<u64>,
    slot_index: u64,
    entry: &MenuEntry,
) {
    let MenuEntry::Item {
        id,
        label,
        shortcut,
        enabled,
        ..
    } = entry
    else {
        return;
    };
    let action = GutterMenuAction::from_raw(*id);
    let row = GUTTER_MENU_CARD_KEY.child(10 + slot_index);
    let fg = if *enabled { context.styles.text.body } else { context.styles.text.dim };
    let icon_fg = if *enabled { context.styles.text.muted } else { context.styles.text.dim };
    writer.begin_container(row, context.styles.shell.controls.menu_item);
    writer.a11y(SemanticRole::MenuItem, label);
    if !*enabled {
        writer.a11y_value("disabled");
        writer.set_disabled(true);
        writer.on_click(command_action(context, Command::Noop));
    } else if let Some(act) = action {
        writer.on_click(route.bind(act.raw()));
    }
    if let Some(act) = action {
        writer.icon_source(row.child(1), act.icon_source(), icon_fg);
    }
    writer.text_styled(row.child(2), fg, label);
    if let Some(hint) = shortcut.as_deref() {
        spacer(writer, context, row.child(3));
        writer.text_styled(row.child(4), context.styles.text.dim, hint);
    }
    writer.end();
}

fn clamp_gutter_menu_origin(anchor_pos: (f32, f32), menu_h: f32, viewport: Size<Px>) -> Point<Px> {
    let (raw_x, raw_y) = if anchor_pos.0.is_finite() && anchor_pos.1.is_finite() {
        anchor_pos
    } else {
        (48.0, 48.0)
    };
    clamp_menu_placement(
        Rect::from_xywh(raw_x, raw_y, 0.0, 0.0),
        Size::new(Px(GUTTER_MENU_WIDTH_PX), Px(menu_h)),
        status_bar_safe_viewport(viewport),
        Px(DEFAULT_POPOVER_MARGIN_PX),
    )
    .map(|p| p.origin())
    .unwrap_or_else(|| Point::new(Px(0.0), Px(0.0)))
}

fn committed_oid_for_line(state: &WorkbenchState, line_number: u64) -> Option<String> {
    if !state.shell.w6.blame_visible {
        return None;
    }
    let rel = crate::workbench_app::emit::editor::blame_ui::resolve_active_blame_target(state)?.display_path;
    if !state.shell.w6.git_gutter_sync.blame_matches_active(&rel) {
        return None;
    }
    let (_, info, _) = lookup_blame_line(&state.shell.w6.blame_lines, line_number)?;
    (!info.is_uncommitted()).then(|| info.oid.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gutter_menu_items_match_blame_open_and_closed_states() {
        assert_eq!(GUTTER_MENU_OP_BASE, 2_000);
        let closed = build_gutter_menu_popup(GutterMenuContext {
            blame_visible: false,
            has_active_doc: true,
            has_committed_oid: false,
        });
        let closed_ids: Vec<u64> = closed
            .entries()
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Item { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(
            closed_ids,
            vec![
                GutterMenuAction::AnnotateWithBlame.raw(),
                GutterMenuAction::ToggleLineNumbers.raw(),
                GutterMenuAction::CopyLineReference.raw(),
            ]
        );

        let open_uncommitted = build_gutter_menu_popup(GutterMenuContext {
            blame_visible: true,
            has_active_doc: true,
            has_committed_oid: false,
        });
        assert!(open_uncommitted.entries().iter().any(|e| matches!(
            e,
            MenuEntry::Item { id, enabled: false, .. } if *id == GutterMenuAction::ShowCommitInGitLog.raw()
        )));
        let open_committed = build_gutter_menu_popup(GutterMenuContext {
            blame_visible: true,
            has_active_doc: true,
            has_committed_oid: true,
        });
        assert!(open_committed.entries().iter().any(|e| matches!(
            e,
            MenuEntry::Item { id, enabled: true, .. } if *id == GutterMenuAction::CopyCommitHash.raw()
        )));
    }

    #[test]
    fn gutter_menu_clamps_strictly_above_status_bar() {
        let vp = Size::new(Px(800.0), Px(600.0));
        let max_bottom = vp.height.0 - crate::workbench_app::chrome::tokens::STATUS_HEIGHT - DEFAULT_POPOVER_MARGIN_PX;
        for blame_open in [false, true] {
            let h = gutter_menu_height_px(blame_open);
            let pt = clamp_gutter_menu_origin((795.0, 595.0), h, vp);
            assert!(pt.x.0 >= DEFAULT_POPOVER_MARGIN_PX && pt.y.0 >= DEFAULT_POPOVER_MARGIN_PX);
            assert!(pt.x.0 + GUTTER_MENU_WIDTH_PX <= vp.width.0 - DEFAULT_POPOVER_MARGIN_PX + 0.01);
            assert!(pt.y.0 + h <= max_bottom + 0.01, "blame={blame_open}: y={} + {h} > {max_bottom}", pt.y.0);
        }
    }
}
