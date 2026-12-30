// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded `Reflog` recovery view alongside `Log` and `Console` in the bottom Git dock.

use kode_core::i18n::ArgValue;
use kpui::prelude::{SemanticRole, SlotWriter};

use super::super::super::common::{
    RenderContext, icon_button_a11y, key, spacer, text_button,
};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_commit::branch_ops::w23_safety::{
    ACTION_W23_REFLOG_CHECKOUT, ACTION_W23_REFLOG_NEW_BRANCH, ACTION_W23_REFLOG_REFRESH,
    encode_w23_action,
};
use crate::workbench_app::i18n::{tr, tr_args};

/// Emits up to 50 real `git reflog` entries with clickable `Checkout` and `New Branch` recovery.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell.git_diff;
    let w23 = &context.shell.branch_flow.w23;
    let route = context.routes.extra_w9.branch_toggle_menu;
    let root = key("kode/git_reflog/root");
    writer.container(root, styles.log_center_pane, |writer| {
        let bar = root.child(1);
        writer.container(bar, styles.log_filter_bar, |writer| {
            let title = tr("git-w23-reflog-title");
            writer.text_styled(bar.child(1), context.styles.text.muted, &title);
            let count = tr_args(
                "git-w23-reflog-count",
                &[("count", ArgValue::Int(w23.reflog_entries.len() as i64))],
            );
            writer.text_styled(bar.child(2), context.styles.text.dim, &count);
            spacer(writer, context, bar.child(3));
            let refresh_lbl = tr("git-w23-reflog-refresh");
            icon_button_a11y(
                writer,
                bar.child(4),
                styles.diff_icon_btn,
                KodeIcon::Refresh,
                context.styles.text.muted,
                route.bind(encode_w23_action(ACTION_W23_REFLOG_REFRESH, 0)),
                (SemanticRole::Button, &refresh_lbl),
            );
        });
        writer.begin_container(root.child(2), styles.diff_divider_h);
        writer.end();

        if w23.reflog_loading && w23.reflog_entries.is_empty() {
            let loading = tr("git-w23-reflog-loading");
            writer.text_styled(root.child(3), context.styles.text.dim, &loading);
            return;
        }
        if let Some(err) = w23.reflog_error.as_deref() {
            writer.text_styled(root.child(4), context.styles.text.error, err);
            return;
        }
        if w23.reflog_entries.is_empty() {
            let empty = tr("git-w23-reflog-empty");
            writer.text_styled(root.child(5), context.styles.text.dim, &empty);
            return;
        }

        let checkout_lbl = tr("git-w23-reflog-checkout");
        let new_branch_lbl = tr("git-w23-reflog-new-branch");
        for (idx, entry) in w23.reflog_entries.iter().take(50).enumerate() {
            emit_reflog_row(
                writer,
                context,
                root.child(100 + idx as u64),
                entry,
                &checkout_lbl,
                &new_branch_lbl,
            );
        }
    });
}

fn emit_reflog_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: kpui::prelude::NodeKey,
    entry: &kode_git::commit_flow::reflog::ReflogEntry,
    checkout_lbl: &str,
    new_branch_lbl: &str,
) {
    let styles = &context.styles.shell.git_diff;
    let route = context.routes.extra_w9.branch_toggle_menu;
    let oid_id = context.intern(&entry.oid);
    let summary = if entry.subject.is_empty() {
        format!("{} {} {}", entry.selector, entry.short_oid, entry.action)
    } else {
        format!(
            "{} {} {}: {}",
            entry.selector, entry.short_oid, entry.action, entry.subject
        )
    };
    writer.container(row, styles.log_row, |writer| {
        writer.text_styled(row.child(1), context.styles.text.body, &summary);
        spacer(writer, context, row.child(2));
        writer.text_styled(row.child(3), context.styles.text.dim, &entry.timestamp);
        text_button(
            writer,
            row.child(4),
            context
                .styles
                .shell
                .controls
                .button_for(checkout_lbl, false),
            checkout_lbl,
            context.styles.text.accent,
            route.bind(encode_w23_action(ACTION_W23_REFLOG_CHECKOUT, oid_id)),
        );
        text_button(
            writer,
            row.child(5),
            context
                .styles
                .shell
                .controls
                .button_for(new_branch_lbl, false),
            new_branch_lbl,
            context.styles.text.body,
            route.bind(encode_w23_action(ACTION_W23_REFLOG_NEW_BRANCH, oid_id)),
        );
    });
}
