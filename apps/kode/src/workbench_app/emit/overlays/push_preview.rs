// @author kongweiguang
#![deny(unsafe_code)]

//! `520x480` Multi-Repo Push Preview dialog showing outgoing commits, `-u` badge, and errors.

use kode_core::i18n::ArgValue;
use kode_git::{OutgoingRepoPreview, summarize_push_previews};
use kpui::prelude::SlotWriter;

use super::modal_kit::{ModalShellSpec, emit_modal_shell};
use crate::workbench_app::emit::common::{RenderContext, command_action, key, text_button};
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::Command;

const MAX_VISIBLE_COMMITS: usize = 12;
const PUSH_PREVIEW_WIDTH_PX: f32 = 520.0;
const MAX_MAPPING_CHARS: usize = 56;
const MAX_COMMIT_LINE_CHARS: usize = 64;

/// Truncates a single display line cleanly on Unicode scalar boundaries.
fn truncate_line(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars || max_chars == 0 {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Emits the Multi-Repo Push Preview dialog when `shell.push_preview_open` is active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.push_preview_open {
        return;
    }
    let root = key("kode/overlay/push-preview");
    let previews = context.shell.outgoing_push_previews.as_slice();
    let summary = summarize_push_previews(previews);
    let width = PUSH_PREVIEW_WIDTH_PX.min((context.viewport.width.0 - 32.0).max(300.0));
    let card = root.child(1);
    let close = context.routes.commit_e2.bind(CommitE2Msg::ClosePushPreview.encode());
    let spec = ModalShellSpec::standard(context, root, card, close, None)
        .with_scrim_style(context.styles.shell.controls.popup_scrim)
        .with_fixed_size(width, 0.0);
    emit_modal_shell(writer, context, spec, |writer| {
        let title = tr("common-push-preview-title");
        writer.text_styled(card.child(1), context.styles.text.title, &title);
        emit_repo_list(writer, context, card.child(10), previews);
        emit_error_block(writer, context, card.child(40));
        emit_footer(writer, context, card.child(90), summary.total_commits);
    });
}

/// Emits target mapping, `-u` badge, diverged marker, and pending commit list rows.
fn emit_repo_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    list_node: kpui::prelude::NodeKey,
    previews: &[OutgoingRepoPreview],
) {
    if previews.is_empty() {
        let empty = tr("common-push-preview-empty");
        writer.text_styled(list_node.child(1), context.styles.text.dim, &empty);
        return;
    }
    for (idx, repo) in previews.iter().enumerate() {
        let row = list_node.child(10 + idx as u64);
        let mapping = truncate_line(
            &if repo.needs_set_upstream {
                format!(
                    "{} -> {}/{} ({})",
                    repo.local_branch, repo.remote, repo.remote_branch, "-u"
                )
            } else {
                format!(
                    "{} -> {}/{}",
                    repo.local_branch, repo.remote, repo.remote_branch
                )
            },
            MAX_MAPPING_CHARS,
        );
        writer.container(row, context.styles.shell.dock.tree_row, |writer| {
            writer.text_styled(row.child(1), context.styles.text.body, &mapping);
            if repo.needs_set_upstream {
                let first_push = "first push"; // I18N-ALLOW: pending shared FTL key
                writer.text_styled(row.child(2), context.styles.text.accent, first_push);
            }
            if repo.diverged {
                let div = tr("common-push-preview-diverged");
                writer.text_styled(row.child(3), context.styles.text.warn, &div);
            }
        });
        if repo.commits.is_empty() {
            let empty = tr("common-push-preview-empty");
            writer.text_styled(row.child(4), context.styles.text.dim, &empty);
            continue;
        }
        let visible = repo.commits.iter().take(MAX_VISIBLE_COMMITS).enumerate();
        for (commit_idx, commit) in visible {
            let line = truncate_line(
                &format!("{} {}", commit.short_oid, commit.subject),
                MAX_COMMIT_LINE_CHARS,
            );
            writer.text_styled(
                row.child(10 + commit_idx as u64),
                context.styles.text.body,
                &line,
            );
        }
        if repo.commits.len() > MAX_VISIBLE_COMMITS {
            let remaining = repo.commits.len() - MAX_VISIBLE_COMMITS;
            let more = format!("+{remaining} more commits"); // I18N-ALLOW: pending shared FTL key
            writer.text_styled(row.child(200), context.styles.text.dim, &more);
        }
    }
}

/// Emits the recoverable error block with Retry, Open Terminal, and Dismiss recovery paths.
fn emit_error_block(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
) {
    let Some(error) = context.shell.branch_flow.error.as_ref() else {
        return;
    };
    writer.container(node, context.styles.shell.dock.commit_footer, |writer| {
        writer.text_styled(node.child(1), context.styles.text.error, &error.message);
        writer.container(
            node.child(2),
            context.styles.shell.frame.fit_row,
            |writer| {
                if error.retry.is_some() {
                    let retry_label = "Retry"; // I18N-ALLOW: pending shared FTL key
                    text_button(
                        writer,
                        node.child(3),
                        context.styles.shell.settings.footer_primary,
                        retry_label,
                        context.styles.text.white,
                        command_action(context, Command::RetryPendingPush),
                    );
                }
                let terminal_label = tr("common-panel-terminal");
                text_button(
                    writer,
                    node.child(4),
                    context.styles.shell.settings.footer_secondary,
                    &terminal_label,
                    context.styles.text.body,
                    command_action(context, Command::FocusTerminal),
                );
            },
        );
    });
}

/// Emits footer Cancel and Push/Retry actions, hiding submit while an op is in flight.
fn emit_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: kpui::prelude::NodeKey,
    total_commits: usize,
) {
    let busy = context.shell.branch_flow.is_busy();
    let has_error = context.shell.branch_flow.error.is_some();
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        let cancel_lbl = tr("common-cancel");
        text_button(
            writer,
            node.child(1),
            context.styles.shell.settings.footer_secondary,
            &cancel_lbl,
            context.styles.text.body,
            context
                .routes
                .commit_e2
                .bind(CommitE2Msg::ClosePushPreview.encode()),
        );
        if !busy && !has_error {
            let push_label = tr_args(
                "common-push-preview-submit",
                &[("count", ArgValue::Int(total_commits as i64))],
            );
            text_button(
                writer,
                node.child(2),
                context.styles.shell.settings.footer_primary,
                &push_label,
                context.styles.text.white,
                command_action(context, Command::CommitAndPush),
            );
        }
    });
}

#[cfg(test)]
mod b9_tests {
    use std::path::Path;
    use std::process::Command;

    use kode_core::WorkbenchSettings;
    use kode_git::{OutgoingCommitItem, OutgoingRepoPreview, RepoId};
    use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, Slot, WindowId};

    use crate::fixture::{WorkbenchSession, create_workbench_runtime};
    use crate::workbench_app::controller::git_commit::branch_ops::types::BranchRetry;
    use crate::workbench_app::controller::git_commit::branch_ops::ui::BranchFlowErrorUi;
    use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
    use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

    fn init_repo(dir: &Path) {
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .output()
                .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
            assert!(out.status.success(), "git {args:?} failed");
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Kode B9"]);
        run(&["config", "user.email", "b9@kode.local"]);
        std::fs::write(dir.join("seed.txt"), "seed\n").expect("write seed");
        run(&["add", "-A"]);
        run(&["commit", "-m", "seed"]);
    }

    fn new_session(root: &Path) -> WorkbenchSession<HeadlessHost> {
        create_workbench_runtime(
            &WorkbenchSettings::new(),
            HeadlessHost::new(Size::new(Px(1440.0), Px(900.0))),
            root,
            WindowId::INVALID,
        )
        .unwrap_or_else(|error| panic!("runtime creation failed: {error}"))
    }

    #[test]
    fn push_preview_card_absorbs_non_button_clicks() {
        let dir = std::env::temp_dir().join(format!(
            "kode-b9-push-preview-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir temp dir");
        init_repo(&dir);

        let mut session = new_session(&dir);
        session
            .dispatch_message(WorkbenchMsg::CommitE2(CommitE2Msg::OpenPushPreview))
            .unwrap_or_else(|e| panic!("open push preview failed: {e}"));

        let card = NodeKey::from_str("kode/overlay/push-preview").child(1);
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .expect("committed overlay slots");
        let idx = slots
            .iter()
            .position(|slot| slot.key == card)
            .expect("push preview card must be emitted");
        assert_ne!(
            slots[idx].binding,
            Slot::NONE_INDEX,
            "push preview card must bind Noop so card-body clicks never fall through to the scrim"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn push_preview_texts(root: &Path, seed: fn(&mut WorkbenchState)) -> Vec<String> {
        let controller = std::rc::Rc::new(std::cell::RefCell::new(
            crate::workbench_app::controller::KodeWorkbench::new(root)
                .unwrap_or_else(|error| panic!("open workbench: {error}")),
        ));
        let (runtime, scope) = super::super::test_kit::mount_seeded_overlay(
            controller,
            Size::new(Px(1280.0), Px(820.0)),
            seed,
        );
        let slots = runtime.kernel().committed_scope_slots(scope).unwrap_or_else(|| panic!("missing slots"));
        slots
            .iter()
            .filter_map(|slot| runtime.kernel().committed_text(scope, slot).map(str::to_string))
            .collect()
    }

    fn sample_preview() -> OutgoingRepoPreview {
        OutgoingRepoPreview {
            repo_id: RepoId::new(1),
            label: "repo".to_owned(),
            remote: "origin".to_owned(),
            local_branch: "main".to_owned(),
            remote_branch: "main".to_owned(),
            needs_set_upstream: true,
            diverged: false,
            force_with_lease: false,
            skip: false,
            commits: vec![OutgoingCommitItem {
                oid: "abcdef1234567890".to_owned(),
                short_oid: "abcdef1".to_owned(),
                subject: "first push commit".to_owned(),
                author: "Kode".to_owned(),
                time_label: "now".to_owned(),
            }],
        }
    }

    #[test]
    fn push_preview_shows_remote_branch_first_push_badge_and_commits() {
        fn seed(state: &mut WorkbenchState) {
            state.shell.push_preview_open = true;
            state.shell.outgoing_push_previews = vec![sample_preview()];
        }
        let ws = super::super::test_kit::TempWorkspace::new("e7-push-preview-ui");
        init_repo(ws.path());
        let texts = push_preview_texts(ws.path(), seed);
        assert!(texts.iter().any(|text| text == "main -> origin/main (-u)"));
        assert!(texts.iter().any(|text| text.contains("abcdef1 first push commit")));
        assert!(texts.iter().any(|text| text == "Push 1 commit(s)"));
    }

    #[test]
    fn push_preview_error_block_exposes_retry_and_open_terminal() {
        fn seed(state: &mut WorkbenchState) {
            state.shell.push_preview_open = true;
            state.shell.outgoing_push_previews = vec![sample_preview()];
            state.shell.branch_flow.error = Some(BranchFlowErrorUi {
                message: "Push rejected (no force push): non-fast-forward".to_owned(),
                retry: Some(BranchRetry::Fetch),
            });
        }
        let ws = super::super::test_kit::TempWorkspace::new("e7-push-preview-err");
        init_repo(ws.path());
        let texts = push_preview_texts(ws.path(), seed);
        assert!(texts.iter().any(|text| text == "Retry"));
        assert!(
            texts.iter().any(
                |text| text.as_str() == crate::workbench_app::i18n::tr("common-panel-terminal")
            )
        );
        assert!(texts.iter().any(|text| text.contains("non-fast-forward")));
    }
}
