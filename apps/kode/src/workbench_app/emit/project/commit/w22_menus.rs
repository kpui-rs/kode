// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 22 Commit popovers keeping the 1:1 panel visually clean while making Stash management,
//! Pre-Commit checks options, and per-file history 100% reachable without permanent accordions.

use kode_core::i18n::ArgValue;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::actions::CommitE2Msg;
use super::menus::{MenuRowTone, emit_menu_header, emit_menu_row, emit_menu_sep};
use super::widgets::{FIXED_ICON_PX, emit_compact_icon_action, emit_fixed_icon};
use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::{RenderContext, spacer};
use crate::workbench_app::i18n::{tr, tr_args};

/// Emits the Stash List popover (`Save Stash`, plus `stash@{0..N}` with Diff/Apply/Pop/Drop).
pub(super) fn emit_stash_list_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let e2 = &context.routes.commit_e2;
    let items = &context.shell.commit_drawers.stash_items;
    let title = tr_args(
        "git-commit-stashes-menu",
        &[("count", ArgValue::Int(items.len() as i64))],
    );
    let close_lbl = tr("git-commit-close");
    let save_lbl = tr("git-stash-save");
    writer.container(node, context.styles.shell.controls.menu, |writer| {
        emit_menu_header(
            writer,
            context,
            node.child(1),
            &title,
            e2.bind(CommitE2Msg::CloseMenu.encode()),
            &close_lbl,
        );
        emit_menu_row(
            writer,
            context,
            node.child(2),
            KodeIcon::Plus,
            &save_lbl,
            MenuRowTone::Normal,
            e2.bind(CommitE2Msg::StashSave.encode()),
        );
        emit_menu_sep(writer, context, node.child(3));
        if items.is_empty() {
            let empty = tr("git-commit-stashes-empty");
            writer.text_styled(node.child(4), context.styles.text.dim, &empty);
            return;
        }
        for (idx, item) in items.iter().take(12).enumerate() {
            emit_stash_list_row(writer, context, node.child(10 + idx as u64), idx, item);
        }
    });
}

/// Emits one `stash@{i}` row inside the Stash List popover with Diff/Apply/Pop/Drop actions.
fn emit_stash_list_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row_node: NodeKey,
    idx: usize,
    item: &kode_git::StashEntry,
) {
    let e2 = &context.routes.commit_e2;
    let idx_u64 = idx as u64;
    let summary = if item.message.is_empty() {
        format!("{} · {}", item.selector, item.branch)
    } else {
        format!("{} · {}", item.selector, item.message)
    };
    let (diff_lbl, apply_lbl, pop_lbl, drop_lbl) = (
        tr("git-stash-diff"),
        tr("git-stash-apply"),
        tr("git-stash-pop"),
        tr("git-stash-drop"),
    );
    writer.container(row_node, context.styles.shell.frame.fit_row, |writer| {
        writer.begin_container(row_node.child(1), context.styles.shell.controls.menu_item);
        writer.on_click(e2.bind(CommitE2Msg::OpenStashContextMenu(idx_u64).encode()));
        writer.a11y(SemanticRole::MenuItem, &summary);
        emit_fixed_icon(
            writer,
            context,
            row_node.child(1).child(1),
            KodeIcon::ListFlat.source(),
            context.styles.text.muted,
            FIXED_ICON_PX,
        );
        writer.text_styled(
            row_node.child(1).child(2),
            context.styles.text.dim_ellipsis,
            &summary,
        );
        writer.end();
        spacer(writer, context, row_node.child(2));
        for (child, icon, color, msg, label) in [
            (3_u64, KodeIcon::DiffSideBySide, context.styles.text.muted, CommitE2Msg::StashDiff(idx_u64), &diff_lbl),
            (4, KodeIcon::Check, context.styles.text.muted, CommitE2Msg::StashApply(idx_u64), &apply_lbl),
            (5, KodeIcon::Refresh, context.styles.text.muted, CommitE2Msg::StashPopAt(idx_u64), &pop_lbl),
            (6, KodeIcon::Trash, context.styles.text.error, CommitE2Msg::StashDropPrompt(idx_u64), &drop_lbl),
        ] {
            emit_compact_icon_action(
                writer, context, row_node.child(child), icon, color, e2.bind(msg.encode()), label,
            );
        }
    });
}

/// Emits the `⇄ ⌄` Pre-Commit Checks popover with real whitespace/newline options and Run Now.
pub(super) fn emit_pre_commit_checks_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
) {
    let e2 = &context.routes.commit_e2;
    let composer = &context.shell.commit_composer;
    let title = tr("git-commit-checks-a11y");
    let close_lbl = tr("git-commit-close");
    let trim_lbl = tr("git-commit-checks-trim-ws");
    let nl_lbl = tr("git-commit-checks-final-nl");
    let run_lbl = tr("git-commit-checks-run-now");
    let trim_tone = if composer.reformat_changed {
        MenuRowTone::Checked
    } else {
        MenuRowTone::Normal
    };
    let nl_tone = if composer.ensure_final_newline {
        MenuRowTone::Checked
    } else {
        MenuRowTone::Normal
    };
    writer.container(node, context.styles.shell.controls.menu, |writer| {
        emit_menu_header(
            writer,
            context,
            node.child(1),
            &title,
            e2.bind(CommitE2Msg::CloseMenu.encode()),
            &close_lbl,
        );
        emit_menu_row(
            writer,
            context,
            node.child(2),
            KodeIcon::Sliders,
            &trim_lbl,
            trim_tone,
            e2.bind(CommitE2Msg::ToggleReformatChecks.encode()),
        );
        emit_menu_row(
            writer,
            context,
            node.child(3),
            KodeIcon::Sliders,
            &nl_lbl,
            nl_tone,
            e2.bind(CommitE2Msg::ToggleEnsureFinalNewline.encode()),
        );
        emit_menu_sep(writer, context, node.child(4));
        emit_menu_row(
            writer,
            context,
            node.child(5),
            KodeIcon::Refresh,
            &run_lbl,
            MenuRowTone::Normal,
            e2.bind(CommitE2Msg::RunPreCommitChecksNow.encode()),
        );
    });
}

/// Emits the compact History popover populated by file row right-click `Show History`.
pub(super) fn emit_file_history_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    path: &str,
) {
    let e2 = &context.routes.commit_e2;
    let close_lbl = tr("git-commit-close");
    let title = tr_args("git-commit-history-title", &[("path", ArgValue::Str(path))]);
    let entries = &context.shell.commit_drawers.file_history_entries;
    writer.container(node, context.styles.shell.controls.menu, |writer| {
        emit_menu_header(
            writer,
            context,
            node.child(1),
            &title,
            e2.bind(CommitE2Msg::CloseMenu.encode()),
            &close_lbl,
        );
        if entries.is_empty() {
            let empty = tr("git-file-history-empty");
            writer.text_styled(node.child(2), context.styles.text.dim, &empty);
            return;
        }
        for (idx, line) in entries.iter().take(12).enumerate() {
            writer.text_styled(
                node.child(10 + idx as u64),
                context.styles.text.dim_ellipsis,
                line,
            );
        }
    });
}
