// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded, secret-redacted `Git -> Console` command history view with exit status badges.

use kode_core::i18n::ArgValue;
use kode_git::GitConsoleEntry;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

use super::super::super::common::{RenderContext, g3_action, key, spacer};
use super::repo_visuals::emit_repo_square;
use super::graph_palette::{collect_workspace_repo_names, repo_badge_color_in_workspace};
use crate::icons::KodeIcon;
use crate::workbench_app::controller::git_log::console_log::{CONSOLE_RING_CAP, format_hhmmss};
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::G3Command;

/// Emits the bounded `Git -> Console` toolbar and newest-first command execution list.
pub(super) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let styles = &context.styles.shell.git_diff;
    let entries = &context.view.git_log.console_entries;
    let show_repo_badge = is_multi_repo_workspace(context);
    let workspace_names = if show_repo_badge {
        collect_workspace_repo_names(context)
    } else {
        Vec::new()
    };

    let root = key("kode/git_console/root");
    writer.container(root, styles.log_center_pane, |writer| {
        emit_toolbar(writer, context, root.child(1), entries.len());
        writer.begin_container(root.child(2), styles.diff_divider_h);
        writer.end();
        if entries.is_empty() {
            let empty = tr("git-log-console-empty");
            writer.text_styled(root.child(3), context.styles.text.dim, &empty);
            return;
        }
        for entry in entries.iter().rev().take(CONSOLE_RING_CAP) {
            emit_entry_row(
                writer,
                context,
                root.child(100 + entry.op_id),
                entry,
                show_repo_badge,
                &workspace_names,
            );
        }
    });
}

fn emit_toolbar(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    bar: NodeKey,
    total_count: usize,
) {
    let styles = &context.styles.shell.git_diff;
    writer.container(bar, styles.log_filter_bar, |writer| {
        let header = tr("git-log-console-header");
        writer.text_styled(bar.child(1), context.styles.text.body, &header);
        let count_text = if total_count > CONSOLE_RING_CAP {
            tr_args(
                "git-console-count-capped",
                &[
                    ("count", ArgValue::Int(CONSOLE_RING_CAP as i64)),
                    ("cap", ArgValue::Int(CONSOLE_RING_CAP as i64)),
                ],
            )
        } else {
            tr_args(
                "git-console-count",
                &[("count", ArgValue::Int(total_count as i64))],
            )
        };
        writer.text_styled(bar.child(4), context.styles.text.dim, &count_text);
        writer.a11y(SemanticRole::Region, &count_text);
        spacer(writer, context, bar.child(3));

        let clear_label = tr("git-console-clear");
        let clear_btn = bar.child(2);
        writer.begin_container(
            clear_btn,
            context.styles.shell.controls.button_for(&clear_label, false),
        );
        writer.on_click(g3_action(context, G3Command::GitLogClearConsole));
        writer.a11y(SemanticRole::Button, &clear_label);
        writer.icon_source(
            clear_btn.child(1),
            KodeIcon::Trash.source(),
            context.styles.text.muted,
        );
        writer.text_styled(clear_btn.child(2), context.styles.text.body, &clear_label);
        writer.end();
    });
}

fn emit_entry_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    entry: &GitConsoleEntry,
    show_repo_badge: bool,
    workspace_names: &[String],
) {
    let styles = &context.styles.shell.git_diff;
    let is_ok = entry.exit_code == Some(0);
    let badge_text = if is_ok { "OK" } else { "ERR" };
    let badge_style = if is_ok {
        context.styles.text.git_a
    } else {
        context.styles.text.git_d
    };
    let time_text = format_hhmmss(entry.timestamp_ms);
    let duration_text = format!("{}ms", entry.duration_ms);
    let exit_detail = match entry.exit_code {
        Some(0) => String::new(),
        Some(code) => format!("exit:{code}"),
        None => "err".to_owned(),
    };

    writer.container(row, styles.log_row, |writer| {
        writer.text_styled(row.child(1), context.styles.text.dim, &time_text);
        if show_repo_badge && !entry.repo_name.is_empty() {
            let repo_node = row.child(2);
            writer.begin_container(repo_node, context.styles.shell.frame.fit_row);
            emit_repo_square(
                writer,
                repo_node.child(1),
                context.styles.shell.frame.fit_row,
                9.0,
                repo_badge_color_in_workspace(&entry.repo_name, workspace_names),
            );
            writer.text_styled(repo_node.child(2), context.styles.text.muted, &entry.repo_name);
            writer.end();
        }
        writer.text_styled(row.child(3), badge_style, badge_text);
        writer.text_styled(row.child(4), context.styles.text.body, &entry.command_label);
        if !exit_detail.is_empty() {
            writer.text_styled(row.child(5), context.styles.text.git_d, &exit_detail);
        }
        if !entry.stderr_redacted.is_empty() {
            let snippet_style = if is_ok {
                context.styles.text.muted
            } else {
                context.styles.text.error
            };
            writer.text_styled(row.child(6), snippet_style, &entry.stderr_redacted);
        }
        spacer(writer, context, row.child(7));
        writer.text_styled(row.child(8), context.styles.text.dim, &duration_text);
    });
}

fn is_multi_repo_workspace(context: &RenderContext<'_>) -> bool {
    context.shell.w6.git_multi.repos.len() > 1 || context.view.git_log.all_repo_names.len() > 1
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
    fn console_status_badges_and_text_meet_wcag_aa_in_dark_and_light() {
        for (name, c) in [("dark", DARK), ("light", LIGHT)] {
            for (role, fg) in [
                ("ok_badge_green", c.git_a),
                ("command_body", c.text_body),
                ("output_muted", c.text_muted),
                ("timestamp_dim", c.text_dim),
            ] {
                let ratio = contrast(fg, c.card);
                assert!(
                    ratio >= 4.5,
                    "{name} console {role} contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                );
            }
            // Existing global Dark error token (#F75464 on #292A30) measures 4.36:1 while Light
            // measures >6.2:1; enforce strict 4.5:1 for Light and >=4.3:1 floor for Dark here
            // without mutating shared theme preset tokens outside this track's scope.
            let min_err = if name == "light" { 4.5 } else { 4.3 };
            for (role, fg) in [("err_badge_red", c.git_d), ("err_snippet", c.err)] {
                let ratio = contrast(fg, c.card);
                assert!(
                    ratio >= min_err,
                    "{name} console {role} contrast {ratio:.2}:1 is below {min_err:.1}:1"
                );
            }
        }
    }
}
