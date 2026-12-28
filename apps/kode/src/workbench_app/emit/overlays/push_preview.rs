// @author kongweiguang
#![deny(unsafe_code)]

//! `520x480` Multi-Repo Push Preview dialog showing outgoing commits, `-u` badge, and force guard.

use kode_git::{OutgoingRepoPreview, summarize_push_previews};
use kpui::prelude::SlotWriter;

use crate::workbench_app::emit::common::{RenderContext, command_action, key, text_button};
use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;

#[allow(
    unused_imports,
    reason = "Blueprint Push Preview modal dimension tokens"
)]
pub(crate) use crate::workbench_app::chrome::tokens::{
    PUSH_PREVIEW_MAX_HEIGHT_PX, PUSH_PREVIEW_WIDTH_PX,
};

/// Emits the Multi-Repo Push Preview dialog when `shell.push_preview_open` is active.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    if !context.shell.push_preview_open {
        return;
    }
    let root = key("kode/overlay/push-preview");
    let previews = context.shell.outgoing_push_previews.as_slice();
    let summary = summarize_push_previews(previews);
    writer.begin_container(root, context.styles.shell.controls.popup_scrim);
    writer.on_click(
        context
            .routes
            .commit_e2
            .bind(CommitE2Msg::ClosePushPreview.encode()),
    );
    let card = root.child(1);
    writer.container(card, context.styles.shell.dock.commit_footer, |writer| {
        // Absorb clicks on the card body so they never fall through to the dismiss scrim.
        writer.on_click(command_action(
            context,
            crate::workbench_app::messages::Command::Noop,
        ));
        let title = crate::workbench_app::i18n::tr("common-push-preview-title");
        writer.text_styled(card.child(1), context.styles.text.title, &title);
        emit_repo_list(writer, context, card.child(10), previews);
        writer.container(
            card.child(90),
            context.styles.shell.frame.fit_row,
            |writer| {
                let cancel_lbl = crate::workbench_app::i18n::tr("common-cancel");
                text_button(
                    writer,
                    card.child(91),
                    context.styles.shell.controls.button_for(&cancel_lbl, false),
                    &cancel_lbl,
                    context.styles.text.body,
                    context
                        .routes
                        .commit_e2
                        .bind(CommitE2Msg::ClosePushPreview.encode()),
                );
                let push_label = crate::workbench_app::i18n::tr_args(
                    "common-push-preview-submit",
                    &[(
                        "count",
                        kode_core::i18n::ArgValue::Int(summary.total_commits as i64),
                    )],
                );
                text_button(
                    writer,
                    card.child(92),
                    context.styles.shell.controls.button_for(&push_label, true),
                    &push_label,
                    context.styles.text.white,
                    command_action(
                        context,
                        crate::workbench_app::messages::Command::CommitAndPush,
                    ),
                );
            },
        );
    });
    writer.end();
}

fn emit_repo_list(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    list_node: kpui::prelude::NodeKey,
    previews: &[OutgoingRepoPreview],
) {
    if previews.is_empty() {
        let empty = crate::workbench_app::i18n::tr("common-push-preview-empty");
        writer.text_styled(list_node.child(1), context.styles.text.dim, &empty);
        return;
    }
    for (idx, repo) in previews.iter().enumerate() {
        let row = list_node.child(10 + idx as u64);
        let mapping = if repo.needs_set_upstream {
            format!("{} -> {} (-u)", repo.local_branch, repo.remote_branch)
        } else {
            format!("{} -> {}", repo.local_branch, repo.remote_branch)
        };
        writer.container(row, context.styles.shell.dock.tree_row, |writer| {
            writer.text_styled(row.child(1), context.styles.text.body, &mapping);
            if repo.diverged {
                let div = crate::workbench_app::i18n::tr("common-push-preview-diverged");
                writer.text_styled(row.child(2), context.styles.text.warn, &div);
            }
        });
    }
}

#[cfg(test)]
mod b9_tests {
    use std::path::Path;
    use std::process::Command;

    use kode_core::WorkbenchSettings;
    use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, Slot, WindowId};

    use crate::fixture::{WorkbenchSession, create_workbench_runtime};
    use crate::workbench_app::emit::project::commit::actions::CommitE2Msg;
    use crate::workbench_app::messages::WorkbenchMsg;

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
            .committed_scope_slots(session.scope)
            .expect("committed slots");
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
}
