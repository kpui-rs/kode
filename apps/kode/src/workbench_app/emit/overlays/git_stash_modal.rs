// @author kongweiguang
#![deny(unsafe_code)]

//! Centered floating modal for Git `Stash Changes…` and `Unstash Changes…` workflows.

#[path = "git_stash_preview.rs"]
mod git_stash_preview;

use kode_core::i18n::ArgValue;
use kode_git::StashEntry;
use kpui::prelude::{LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter};

use crate::workbench_app::emit::bottom::git_log::log_models::{StashDialogMode, StashPreviewState};
use crate::workbench_app::emit::common::{RenderContext, command_action, key, spacer, text_button};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

/// Maximum visible stash rows inside the Unstash modal list container.
const MAX_VISIBLE_STASH_ROWS: usize = 12;
/// Fixed logical width of the Unstash modal card so confirmation banners retain generous padding.
const UNSTASH_MODAL_WIDTH_PX: f32 = 560.0;
/// Combined horizontal chrome inside the Unstash confirm banner (`18px` card pad + `1px` border + `10px` box pad per side).
#[cfg(test)]
const UNSTASH_CONFIRM_BANNER_CHROME_PX: f32 = (18.0 + 1.0 + 10.0) * 2.0;

/// Returns the clamped logical width for the Unstash modal card on the current viewport.
fn unstash_modal_width_px(viewport_width_px: f32) -> f32 {
    (viewport_width_px - 48.0).clamp(320.0, UNSTASH_MODAL_WIDTH_PX)
}

/// Emits the centered Stash / Unstash modal when active on `GitLogController`.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let Some(modal) = context.view.git_log.stash_modal.as_ref() else {
        return;
    };
    let node = key("kode/git_log/stash_modal_overlay");
    let controls = &context.styles.shell.controls;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    writer.begin_container(node, controls.scrim);
    crate::workbench_app::emit::overlays::mark_scrim_a11y(writer);
    writer.on_click(sel(GitLogController::ref_stash_cancel_payload()));

    let dialog = node.child(1);
    let title = match &modal.mode {
        StashDialogMode::Push { .. } => tr("git-stash-modal-title"),
        StashDialogMode::Unstash { .. } => tr("git-stash-modal-unstash-title"),
    };
    let dialog_style = match &modal.mode {
        StashDialogMode::Push { .. } => controls.dialog,
        StashDialogMode::Unstash { .. } => controls.wide_dialog,
    };
    writer.begin_container(dialog, dialog_style);
    if matches!(&modal.mode, StashDialogMode::Unstash { .. })
        && let Ok(ov) = LayoutOverride::new_checked(
            unstash_modal_width_px(context.viewport.width.0),
            0.0,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_W,
        )
    {
        writer.set_layout_override(ov);
    }
    writer.a11y(SemanticRole::Dialog, &title);
    writer.on_click(command_action(context, Command::Noop));

    emit_header(writer, context, dialog.child(1), &title, &modal.repo_name);
    match &modal.mode {
        StashDialogMode::Push {
            message,
            include_untracked,
            error,
        } => {
            emit_push_body(
                writer,
                context,
                dialog.child(2),
                message,
                *include_untracked,
                error.as_deref(),
            );
            emit_push_footer(writer, context, dialog.child(3));
        }
        StashDialogMode::Unstash {
            entries,
            selected_index,
            confirm_drop_selector,
            ..
        } => {
            let active_confirm = confirm_drop_selector
                .as_deref()
                .filter(|sel| entries.get(*selected_index).is_some_and(|e| e.selector == *sel));
            emit_unstash_body(writer, context, dialog.child(2), &modal.mode, active_confirm);
            if active_confirm.is_some() {
                git_stash_preview::emit_drop_confirm_footer(writer, context, dialog.child(3));
            } else {
                emit_unstash_footer(writer, context, dialog.child(3), !entries.is_empty());
            }
        }
    }

    writer.end();
    writer.end();
}

fn emit_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    header: NodeKey,
    title: &str,
    repo_name: &str,
) {
    writer.container(header, context.styles.shell.frame.fit_row, |writer| {
        writer.icon_source(
            header.child(1),
            KodeIcon::ListFlat.source(),
            context.styles.text.accent,
        );
        writer.text_styled(header.child(2), context.styles.text.title, title);
        spacer(writer, context, header.child(3));
        if !repo_name.is_empty() {
            writer.text_styled(header.child(4), context.styles.text.dim, repo_name);
        }
    });
}

fn emit_push_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    body: NodeKey,
    message: &str,
    include_untracked: bool,
    error: Option<&str>,
) {
    let controls = &context.styles.shell.controls;
    let styles = &context.styles.shell.git_diff;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);

    let input = body.child(1);
    writer.container(input, context.styles.shell.dock.input, |writer| {
        let placeholder = tr("git-stash-modal-msg-placeholder");
        let (shown, style) = if message.is_empty() {
            (placeholder.as_str(), styles.log_filter_placeholder)
        } else {
            (message, styles.log_filter_text)
        };
        writer.text_styled(input.child(1), style, shown);
    });

    let toggle = body.child(2);
    let label = tr("git-stash-modal-include-untracked");
    writer.begin_container(toggle, controls.menu_item);
    writer.a11y(SemanticRole::Button, &label);
    writer.a11y_value(if include_untracked {
        "checked"
    } else {
        "unchecked"
    });
    writer.on_click(sel(GitLogController::ref_stash_toggle_untracked_payload()));
    let mark = if include_untracked { "\u{2611}" } else { "\u{2610}" };
    let mark_style = if include_untracked {
        context.styles.text.accent
    } else {
        context.styles.text.dim
    };
    writer.text_styled(toggle.child(1), mark_style, mark);
    writer.text_styled(toggle.child(2), context.styles.text.body, &label);
    writer.end();

    if let Some(err) = error {
        writer.text_styled(body.child(3), context.styles.text.error, err);
    }
}

fn emit_push_footer(writer: &mut SlotWriter, context: &RenderContext<'_>, footer: NodeKey) {
    let controls = &context.styles.shell.controls;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    writer.container(footer, context.styles.shell.frame.fit_row, |writer| {
        let view_label = tr("git-stash-modal-view-unstash");
        text_button(
            writer,
            footer.child(1),
            controls.button,
            &view_label,
            context.styles.text.muted,
            sel(GitLogController::ref_stash_switch_to_unstash_payload()),
        );
        spacer(writer, context, footer.child(2));
        let cancel_label = tr("common-cancel");
        text_button(
            writer,
            footer.child(3),
            controls.button,
            &cancel_label,
            context.styles.text.body,
            sel(GitLogController::ref_stash_cancel_payload()),
        );
        let stash_label = tr("git-stash-modal-stash-btn");
        text_button(
            writer,
            footer.child(4),
            controls.button_for(&stash_label, true),
            &stash_label,
            context.styles.text.white,
            sel(GitLogController::ref_stash_confirm_push_payload()),
        );
    });
}

fn emit_unstash_body(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    body: NodeKey,
    mode: &StashDialogMode,
    confirm_drop_selector: Option<&str>,
) {
    let StashDialogMode::Unstash {
        entries,
        selected_index,
        error,
        preview,
        ..
    } = mode
    else {
        return;
    };
    let styles = &context.styles.shell.git_diff;
    let list_node = body.child(1);
    writer.container(list_node, styles.log_meta_box, |writer| {
        if entries.is_empty() {
            let empty = tr("git-stash-modal-empty");
            writer.text_styled(list_node.child(1), context.styles.text.dim, &empty);
            return;
        }
        let start = selected_index.saturating_sub(MAX_VISIBLE_STASH_ROWS / 2);
        let end = (start + MAX_VISIBLE_STASH_ROWS).min(entries.len());
        for (slot, entry) in entries[start..end].iter().enumerate() {
            let real_index = start + slot;
            emit_stash_row(
                writer,
                context,
                list_node.child(10 + slot as u64),
                entry,
                real_index,
                real_index == *selected_index,
            );
        }
    });

    if !entries.is_empty() && !matches!(preview, StashPreviewState::Idle) {
        git_stash_preview::emit_preview_pane(writer, context, body.child(2), preview);
    }

    if let Some(selector) = confirm_drop_selector {
        git_stash_preview::emit_drop_confirm_banner(writer, context, body.child(3), selector);
    }

    if let Some(err) = error.as_deref() {
        writer.text_styled(body.child(4), context.styles.text.error, err);
    }
}

fn emit_stash_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &StashEntry,
    index: usize,
    selected: bool,
) {
    let controls = &context.styles.shell.controls;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    let summary = if entry.message.is_empty() {
        entry.branch.clone()
    } else {
        entry.message.clone()
    };
    let a11y_label = format!("{} {} {}", entry.selector, entry.branch, summary);
    let row_style = if selected {
        context.styles.shell.dock.tree_row_selected
    } else {
        controls.menu_item
    };
    writer.begin_container(row, row_style);
    writer.a11y(SemanticRole::Button, &a11y_label);
    writer.a11y_value(if selected { "selected" } else { "unselected" });
    writer.on_click(sel(GitLogController::ref_stash_select_payload(index)));

    let indicator = if selected { "\u{25b8}" } else { " " };
    writer.text_styled(
        row.child(1),
        if selected {
            context.styles.text.accent
        } else {
            context.styles.text.dim
        },
        indicator,
    );
    writer.text_styled(
        row.child(2),
        if selected {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        },
        &entry.selector,
    );
    if !entry.branch.is_empty() {
        writer.text_styled(row.child(3), context.styles.text.dim, &entry.branch);
    }
    writer.text_styled(
        row.child(4),
        if selected {
            context.styles.text.title
        } else {
            context.styles.text.body
        },
        &summary,
    );
    spacer(writer, context, row.child(5));
    let files_badge = tr_args(
        "git-stash-modal-files",
        &[("count", ArgValue::Int(entry.file_count as i64))],
    );
    writer.text_styled(row.child(6), context.styles.text.dim, &files_badge);
    if !entry.relative_time.is_empty() {
        writer.text_styled(row.child(7), context.styles.text.dim, &entry.relative_time);
    }
    writer.end();
}

fn emit_unstash_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    footer: NodeKey,
    has_selection: bool,
) {
    let controls = &context.styles.shell.controls;
    let sel = |raw| context.routes.git_log_select_branch.bind(raw);
    let noop = command_action(context, Command::Noop);
    writer.container(footer, context.styles.shell.frame.fit_row, |writer| {
        let new_label = tr("git-stash-modal-new-stash");
        text_button(
            writer,
            footer.child(1),
            controls.button,
            &new_label,
            context.styles.text.muted,
            sel(GitLogController::ref_stash_switch_to_push_payload()),
        );
        spacer(writer, context, footer.child(2));

        let apply_label = tr("git-stash-modal-apply-btn");
        text_button(
            writer,
            footer.child(3),
            controls.button,
            &apply_label,
            if has_selection {
                context.styles.text.body
            } else {
                context.styles.text.dim
            },
            if has_selection {
                sel(GitLogController::ref_stash_apply_selected_payload())
            } else {
                noop
            },
        );
        let pop_label = tr("git-stash-modal-pop-btn");
        text_button(
            writer,
            footer.child(4),
            controls.button_for(&pop_label, has_selection),
            &pop_label,
            if has_selection {
                context.styles.text.white
            } else {
                context.styles.text.dim
            },
            if has_selection {
                sel(GitLogController::ref_stash_pop_selected_payload())
            } else {
                noop
            },
        );
        let drop_label = tr("git-stash-modal-drop-btn");
        text_button(
            writer,
            footer.child(5),
            controls.button,
            &drop_label,
            if has_selection {
                context.styles.text.error
            } else {
                context.styles.text.dim
            },
            if has_selection {
                sel(GitLogController::ref_stash_drop_selected_payload())
            } else {
                noop
            },
        );
        let close_label = tr("git-stash-modal-close-btn");
        text_button(
            writer,
            footer.child(6),
            controls.button,
            &close_label,
            context.styles.text.body,
            sel(GitLogController::ref_stash_cancel_payload()),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_app::emit::bottom::git_log::log_models::StashModalState;

    #[test]
    fn stash_modal_ftl_keys_resolve_cleanly() {
        for key in [
            "git-stash-modal-title",
            "git-stash-modal-unstash-title",
            "git-stash-modal-msg-placeholder",
            "git-stash-modal-include-untracked",
            "git-stash-modal-stash-btn",
            "git-stash-modal-apply-btn",
            "git-stash-modal-pop-btn",
            "git-stash-modal-drop-btn",
            "git-stash-modal-close-btn",
            "git-stash-modal-empty",
            "git-stash-modal-preview-empty",
            "git-stash-modal-preview-binary",
            "git-stash-modal-drop-confirm-desc",
            "git-stash-modal-drop-confirm-btn",
        ] {
            let val = tr(key);
            assert!(!val.trim().is_empty(), "empty translation for {key}");
            assert!(!val.contains("[[MISSING:"), "missing translation for {key}: {val}");
        }
        let state = StashModalState::new_unstash(std::path::PathBuf::new(), "repo".to_owned(), Vec::new());
        assert!(state.selected_entry().is_none());
    }

    /// Estimates rendered single-line width conservatively for ASCII and wide CJK glyphs at `12px`.
    fn conservative_text_width_px(text: &str) -> f32 {
        text.chars()
            .map(|ch| if ch.is_ascii() { 7.2 } else { 12.5 })
            .sum()
    }

    #[test]
    fn unstash_confirm_banner_leaves_generous_right_padding() {
        let banner_inner_w = UNSTASH_MODAL_WIDTH_PX - UNSTASH_CONFIRM_BANNER_CHROME_PX;
        let desc = tr("git-stash-modal-drop-confirm-desc");
        let estimated_w = conservative_text_width_px(&desc);
        let spare_px = banner_inner_w - estimated_w;
        assert!(
            spare_px >= 16.0,
            "confirm desc {desc:?} estimated {estimated_w:.1}px leaves only {spare_px:.1}px in {banner_inner_w:.1}px box"
        );
        assert_eq!(unstash_modal_width_px(1280.0), UNSTASH_MODAL_WIDTH_PX);
        assert_eq!(unstash_modal_width_px(400.0), 352.0);
    }

    #[test]
    fn unstash_modal_card_lays_out_at_560px_in_1280x820_viewport() {
        let dir = std::env::temp_dir().join(format!("kode-w54-stash-w-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); let _ = std::fs::create_dir_all(&dir); let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
        let _ = std::process::Command::new("git").args(["init", "-q"]).current_dir(&dir).status();
        let host = kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(kpui::prelude::Px(1280.0), kpui::prelude::Px(820.0)));
        let mut session = crate::fixture::create_workbench_runtime(&kode_core::WorkbenchSettings::new(), host, &dir, kpui::prelude::WindowId::INVALID)
            .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        session.controller.borrow_mut().git_log_mut().open_unstash_modal(dir.clone()).unwrap_or_else(|e| panic!("open unstash modal failed: {e}"));
        let _ = session.runtime.rebuild_frame();
        let overlay = session.scopes.overlay;
        let card_key = key("kode/git_log/stash_modal_overlay").child(1);
        let slot = session.runtime.kernel().committed_scope_slots(overlay).unwrap_or_default().iter().find(|s| s.key == card_key)
            .unwrap_or_else(|| panic!("missing unstash modal card slot"));
        let style = session.runtime.style_table().get(slot.style).unwrap_or_else(|e| panic!("missing style: {e}"));
        let max_w = match style.layout().width() {
            kpui::prelude::Sizing::Grow { max: Some(m), .. } | kpui::prelude::Sizing::MinMax { max: m, .. } => m.0,
            other => panic!("expected bounded max width, got {other:?}"),
        };
        assert!((max_w - UNSTASH_MODAL_WIDTH_PX).abs() < 0.01, "max_w={max_w}");
        let over = session.runtime.kernel().committed_layout_override(overlay, kpui::types::LocalNodeKey::semantic(card_key))
            .unwrap_or_else(|| panic!("missing unstash layout override"));
        assert!((over.width_px() - UNSTASH_MODAL_WIDTH_PX).abs() < 0.01);
        let popup_bg = crate::workbench_app::theme::DARK.popup.0;
        assert!(session.runtime.frame_plan().quads().iter().any(|q| q.bg_color_a == popup_bg && (q.bounds[2] - UNSTASH_MODAL_WIDTH_PX).abs() < 0.5));
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
