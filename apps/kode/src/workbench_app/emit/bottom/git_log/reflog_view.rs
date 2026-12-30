// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded `Reflog` recovery view alongside `Log` and `Console` in the bottom Git dock.

use kode_core::i18n::ArgValue;
use kode_git::commit_flow::reflog::ReflogEntry;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::common::{
    RenderContext, icon_button_a11y, key, spacer, text_button,
};
use super::repo_visuals::emit_repo_square;
use super::graph_icons::{apply_fixed_h, apply_fixed_size};
use super::graph_palette::{collect_workspace_repo_names, repo_badge_color_in_workspace};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_commit::branch_ops::w23_safety::{
    ACTION_W23_REFLOG_CHECKOUT, ACTION_W23_REFLOG_CLEAR_FILTER, ACTION_W23_REFLOG_COPY_OID,
    ACTION_W23_REFLOG_FOCUS_FILTER, ACTION_W23_REFLOG_NEW_BRANCH, ACTION_W23_REFLOG_REFRESH,
    ACTION_W23_REFLOG_REVEAL, ACTION_W23_REFLOG_SHOW_MORE, W23GitSafetyUi, encode_w23_action,
};
use crate::workbench_app::i18n::{tr, tr_args};

/// Reflog rows host `27px` bordered buttons inside `log_row`'s `6px` vertical padding and clip box.
const REFLOG_ROW_HEIGHT_PX: f32 = 40.0;

/// Emits paginated `git reflog` entries with quick filter, repo badge, and recovery actions.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell.git_diff;
    let w23 = &context.shell.branch_flow.w23;
    let filter_active = !w23.reflog_filter.trim().is_empty();
    let filtered: Vec<&ReflogEntry> = w23
        .reflog_entries
        .iter()
        .filter(|entry| W23GitSafetyUi::reflog_matches(entry, &w23.reflog_filter))
        .collect();
    let limit = w23.effective_reflog_limit();
    let shown_count = filtered.len().min(limit);
    let has_more_rows = filtered.len() > limit || w23.reflog_has_more;

    let root = key("kode/git_reflog/root");
    writer.container(root, styles.log_center_pane, |writer| {
        emit_toolbar(
            writer,
            context,
            root.child(1),
            ReflogToolbarState {
                filtered_len: filtered.len(),
                total_len: w23.reflog_entries.len(),
                filter_active,
                has_more_backend: w23.reflog_has_more,
            },
        );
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
        if filtered.is_empty() {
            emit_no_matches_row(writer, context, root.child(6));
            return;
        }

        let reveal_lbl = tr("git-w26-reflog-reveal");
        let copy_lbl = tr("git-w26-reflog-copy-oid");
        let checkout_lbl = tr("git-w23-reflog-checkout");
        let new_branch_lbl = tr("git-w23-reflog-new-branch");
        for (idx, entry) in filtered.iter().take(limit).enumerate() {
            emit_reflog_row(
                writer,
                context,
                root.child(100 + idx as u64),
                entry,
                &reveal_lbl,
                &copy_lbl,
                &checkout_lbl,
                &new_branch_lbl,
            );
        }

        if has_more_rows {
            emit_pager_footer(
                writer,
                context,
                root.child(900),
                shown_count,
                filtered.len(),
                w23.reflog_has_more,
            );
        }
    });
}

struct ReflogToolbarState {
    filtered_len: usize,
    total_len: usize,
    filter_active: bool,
    has_more_backend: bool,
}

fn emit_toolbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    bar: NodeKey,
    state: ReflogToolbarState,
) {
    let styles = &context.styles.shell.git_diff;
    let route = context.routes.extra_w9.branch_toggle_menu;
    writer.container(bar, styles.log_filter_bar, |writer| {
        let title = tr("git-w23-reflog-title");
        writer.text_styled(bar.child(1), context.styles.text.muted, &title);
        if let Some(repo_name) = active_multi_repo_name(context) {
            emit_repo_badge(writer, context, bar.child(10), &repo_name);
        }
        let count_text = format_reflog_count(&state);
        writer.text_styled(bar.child(2), context.styles.text.dim, &count_text);
        writer.a11y(SemanticRole::Region, &count_text);
        emit_filter_box(writer, context, bar.child(11));
        if state.filter_active {
            let clear_lbl = tr("git-w26-reflog-clear-filter");
            text_button(
                writer,
                bar.child(12),
                styles.log_chip,
                &clear_lbl,
                context.styles.text.accent,
                route.bind(encode_w23_action(ACTION_W23_REFLOG_CLEAR_FILTER, 0)),
            );
        }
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
}

fn emit_repo_badge(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    badge: NodeKey,
    repo_name: &str,
) {
    let workspace_names = collect_workspace_repo_names(context);
    let badge_a11y = tr_args(
        "git-w26-reflog-repo-a11y",
        &[("repo", ArgValue::Str(repo_name))],
    );
    writer.begin_container(badge, context.styles.shell.frame.fit_row);
    writer.a11y(SemanticRole::Region, &badge_a11y);
    emit_repo_square(
        writer,
        badge.child(1),
        context.styles.shell.frame.fit_row,
        10.0,
        repo_badge_color_in_workspace(repo_name, &workspace_names),
    );
    writer.text_styled(badge.child(2), context.styles.text.body, repo_name);
    writer.end();
}

fn format_reflog_count(state: &ReflogToolbarState) -> String {
    if state.filter_active {
        tr_args(
            "git-w26-reflog-count-filtered",
            &[
                ("count", ArgValue::Int(state.filtered_len as i64)),
                ("total", ArgValue::Int(state.total_len as i64)),
            ],
        )
    } else if state.has_more_backend {
        tr_args(
            "git-w26-reflog-count-more",
            &[("count", ArgValue::Int(state.total_len as i64))],
        )
    } else {
        tr_args(
            "git-w23-reflog-count",
            &[("count", ArgValue::Int(state.total_len as i64))],
        )
    }
}

fn emit_filter_box(writer: &mut SlotWriter, context: &RenderContext<'_>, filter_box: NodeKey) {
    let styles = &context.styles.shell.git_diff;
    let w23 = &context.shell.branch_flow.w23;
    let route = context.routes.extra_w9.branch_toggle_menu;
    let filter_a11y = tr("git-w26-reflog-filter-a11y");
    let placeholder = tr("git-w26-reflog-filter-placeholder");
    writer.begin_container(filter_box, context.styles.shell.dock.input);
    apply_fixed_size(writer, 220.0, 22.0);
    writer.a11y(SemanticRole::TextBox, &filter_a11y);
    writer.on_click(route.bind(encode_w23_action(ACTION_W23_REFLOG_FOCUS_FILTER, 0)));
    writer.icon_source(
        filter_box.child(1),
        KodeIcon::Search.source(),
        context.styles.text.muted,
    );
    let (shown, style) = if w23.reflog_filter.is_empty() {
        (placeholder.as_str(), styles.log_filter_placeholder)
    } else {
        (w23.reflog_filter.as_str(), styles.log_filter_text)
    };
    writer.text_styled(filter_box.child(2), style, shown);
    writer.end();
}

fn emit_no_matches_row(writer: &mut SlotWriter, context: &RenderContext<'_>, row: NodeKey) {
    let route = context.routes.extra_w9.branch_toggle_menu;
    writer.begin_container(row, context.styles.shell.git_diff.log_row);
    apply_fixed_h(writer, REFLOG_ROW_HEIGHT_PX);
    let empty = tr("git-w26-reflog-no-matches");
    writer.text_styled(row.child(1), context.styles.text.dim, &empty);
    spacer(writer, context, row.child(2));
    let clear_lbl = tr("git-w26-reflog-clear-filter");
    text_button(
        writer,
        row.child(3),
        context.styles.shell.controls.button_for(&clear_lbl, false),
        &clear_lbl,
        context.styles.text.accent,
        route.bind(encode_w23_action(ACTION_W23_REFLOG_CLEAR_FILTER, 0)),
    );
    writer.end();
}

fn emit_pager_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    shown_count: usize,
    total_filtered: usize,
    has_more_backend: bool,
) {
    let route = context.routes.extra_w9.branch_toggle_menu;
    let key_name = if has_more_backend {
        "git-w26-reflog-page-count-more"
    } else {
        "git-w26-reflog-page-count"
    };
    let page_lbl = tr_args(
        key_name,
        &[
            ("count", ArgValue::Int(shown_count as i64)),
            ("total", ArgValue::Int(total_filtered as i64)),
        ],
    );
    let more_lbl = tr("git-w26-reflog-show-more");
    writer.begin_container(row, context.styles.shell.git_diff.log_row);
    apply_fixed_h(writer, REFLOG_ROW_HEIGHT_PX);
    writer.text_styled(row.child(1), context.styles.text.dim, &page_lbl);
    writer.a11y(SemanticRole::Region, &page_lbl);
    spacer(writer, context, row.child(2));
    text_button(
        writer,
        row.child(3),
        context.styles.shell.controls.button_for(&more_lbl, false),
        &more_lbl,
        context.styles.text.accent,
        route.bind(encode_w23_action(ACTION_W23_REFLOG_SHOW_MORE, 0)),
    );
    writer.end();
}

#[allow(
    clippy::too_many_arguments,
    reason = "Pre-translated action labels are hoisted outside the row loop to avoid repeat lookups"
)]
fn emit_reflog_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &ReflogEntry,
    reveal_lbl: &str,
    copy_lbl: &str,
    checkout_lbl: &str,
    new_branch_lbl: &str,
) {
    let styles = &context.styles.shell.git_diff;
    let route = context.routes.extra_w9.branch_toggle_menu;
    let oid_id = context.intern(&entry.oid);
    let reveal_a11y = tr_args(
        "git-w26-reflog-reveal-a11y",
        &[("short", ArgValue::Str(&entry.short_oid))],
    );
    let copy_a11y = tr_args(
        "git-w26-reflog-copy-oid-a11y",
        &[("short", ArgValue::Str(&entry.short_oid))],
    );
    let action_style = reflog_action_style(context, &entry.action);
    writer.begin_container(row, styles.log_row);
    apply_fixed_h(writer, REFLOG_ROW_HEIGHT_PX);
    {
        // Clickable lead area reveals the commit directly in Git Log without colliding with sibling buttons.
        let lead = row.child(1);
        writer.begin_container(lead, context.styles.shell.frame.fit_row);
        writer.on_click(route.bind(encode_w23_action(ACTION_W23_REFLOG_REVEAL, oid_id)));
        writer.a11y(SemanticRole::Button, &reveal_a11y);
        writer.text_styled(lead.child(1), context.styles.text.accent, &entry.selector);
        writer.text_styled(lead.child(2), context.styles.text.muted, &entry.short_oid);
        writer.text_styled(lead.child(3), action_style, &entry.action);
        if !entry.subject.is_empty() {
            writer.text_styled(lead.child(4), context.styles.text.body, &entry.subject);
        }
        writer.end();
        spacer(writer, context, row.child(2));
        writer.text_styled(row.child(3), context.styles.text.dim, &entry.timestamp);
        let reveal_btn = row.child(7);
        writer.begin_container(
            reveal_btn,
            context.styles.shell.controls.button_for(reveal_lbl, false),
        );
        writer.on_click(route.bind(encode_w23_action(ACTION_W23_REFLOG_REVEAL, oid_id)));
        writer.a11y(SemanticRole::Button, &reveal_a11y);
        writer.text_styled(reveal_btn.child(1), context.styles.text.accent, reveal_lbl);
        writer.end();
        let copy_btn = row.child(6);
        writer.begin_container(
            copy_btn,
            context.styles.shell.controls.button_for(copy_lbl, false),
        );
        writer.on_click(route.bind(encode_w23_action(ACTION_W23_REFLOG_COPY_OID, oid_id)));
        writer.a11y(SemanticRole::Button, &copy_a11y);
        writer.text_styled(copy_btn.child(1), context.styles.text.body, copy_lbl);
        writer.end();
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
    }
    writer.end();
}

fn reflog_action_style(context: &RenderContext<'_>, action: &str) -> kpui::prelude::StyleId {
    let lower = action.to_ascii_lowercase();
    if lower.starts_with("commit") || lower.starts_with("merge") {
        context.styles.text.git_a
    } else if lower.starts_with("reset")
        || lower.starts_with("rebase")
        || lower.starts_with("revert")
    {
        context.styles.text.warn
    } else if lower.starts_with("checkout") || lower.starts_with("branch") {
        context.styles.text.accent
    } else {
        context.styles.text.muted
    }
}

/// Returns the active sub-repository name when a workspace contains multiple repositories.
fn active_multi_repo_name(context: &RenderContext<'_>) -> Option<String> {
    let multi = &context.shell.w6.git_multi;
    if multi.repos.len() <= 1 {
        return None;
    }
    if let Some(active) = multi.repos.iter().find(|repo| repo.is_active) {
        return Some(active.name.clone());
    }
    if let Some(idx) = multi.active_index
        && let Some(repo) = multi.repos.get(idx)
    {
        return Some(repo.name.clone());
    }
    if let Some(active_name) = context
        .shell
        .branch_flow
        .w23
        .active_draft_repo
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        && !active_name.is_empty()
    {
        return Some(active_name);
    }
    if !context.view.git_log.repo_name.is_empty() {
        return Some(context.view.git_log.repo_name.clone());
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::workbench_app::theme::{DARK, LIGHT};
    use kpui::types::Color;

    fn relative_luminance(color: Color) -> f32 {
        let [r, g, b, _] = color.to_rgba8_premul();
        let lin = |ch: u8| {
            let s = f32::from(ch) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(fg: Color, bg: Color) -> f32 {
        let a = relative_luminance(fg);
        let b = relative_luminance(bg);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn reflog_badges_and_actions_meet_wcag_aa_in_dark_and_light() {
        for (name, c) in [("dark", DARK), ("light", LIGHT)] {
            for (role, fg) in [
                ("selector_accent", c.accent),
                ("commit_badge_green", c.git_a),
                ("reset_badge_warn", c.warn),
                ("err_badge_red", c.git_d),
                ("err_text", c.err),
                ("subject_body", c.text_body),
                ("oid_muted", c.text_muted),
                ("timestamp_dim", c.text_dim),
            ] {
                let ratio = contrast(fg, c.card);
                assert!(
                    ratio >= 4.5,
                    "{name} reflog {role} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                );
            }
        }
    }

    #[test]
    fn reflog_row_height_fits_bordered_action_buttons_without_clipping() {
        // `log_row` applies 6px top + 6px bottom padding under `Overflow::Clip`,
        // and `button_for` pill buttons are 27px tall with 1px borders on all four sides.
        const { assert!(super::REFLOG_ROW_HEIGHT_PX - 12.0 >= 27.0); }
    }
}
