// @author kongweiguang
#![deny(unsafe_code)]

//! Wave E / WP-E2 §7.1 deterministic regression tests for Commit panel, Changelists, backups,
//! Push Preview, Diverged banner actions, and `MultilineTextInput` composer.

#[path = "tests_e8_commit_ui.rs"]
mod tests_e8_commit_ui;

use std::collections::BTreeSet;

use kode_git::{
    ChangelistStore, CommitPanelMode, DiscardBackupStore, MAX_DISCARD_BACKUPS, OutgoingCommitItem,
    OutgoingRepoPreview, PushExecutionPlan, RepoId, UndoLastCommitPlan, plan_push_execution,
    plan_undo_last_commit, summarize_push_previews,
};

use super::actions::CommitE2Msg;
use super::composer::{
    AiCommitTaskHandle, COMPOSER_MAX_HEIGHT_PX, COMPOSER_MIN_HEIGHT_PX, CommitComposerState,
    MAX_AI_DIFF_CONTEXT_BYTES, MAX_MESSAGE_HISTORY, action_bar_button_widths,
};
use super::drawers::{CommitDrawersState, HOVER_CARD_OPEN_MS};

#[test]
fn action_bar_commit_and_push_buttons_fit_268px_without_clipping() {
    let font_px = crate::workbench_app::chrome::tokens::font_scale().sm().0;
    for panel_w in [268.0_f32, 280.0_f32] {
        for (commit_label, push_label) in [
            ("Commit", "Commit and Push..."),
            ("提交 (I)", "提交并推送(P)..."),
        ] {
            let (commit_w, push_w) = action_bar_button_widths(panel_w, commit_label, push_label);
            // Horizontal chrome: 12px left + 12px right padding + 1px left + 1px right border = 26px.
            let inner_commit_w = commit_w - 26.0;
            let inner_push_w = push_w - 26.0;
            let shaped_commit_w = super::repo_palette::measure_button_label_width(commit_label, font_px);
            let shaped_push_w = super::repo_palette::measure_button_label_width(push_label, font_px);
            assert!(
                inner_commit_w >= shaped_commit_w + 4.0,
                "commit button clipped for {commit_label:?} at {panel_w}px: commit_w={commit_w}, inner={inner_commit_w}, shaped={shaped_commit_w}"
            );
            assert!(
                inner_push_w >= shaped_push_w + 4.0,
                "commit-and-push button clipped for {push_label:?} at {panel_w}px: push_w={push_w}, inner={inner_push_w}, shaped={shaped_push_w}"
            );
            let total = 46.0 + commit_w + push_w;
            assert!(
                total <= panel_w + 0.01,
                "action bar overflowed for ({commit_label:?}, {push_label:?}) at {panel_w}px: total={total} > {panel_w}"
            );
        }
    }
}

#[test]
fn commit_tree_click_opens_diff_f4_opens_source() {
    let encoded = CommitE2Msg::OpenDiff(42).encode();
    assert_eq!(CommitE2Msg::decode(encoded), CommitE2Msg::OpenDiff(42));
    assert_ne!(
        CommitE2Msg::decode(CommitE2Msg::AddToGitignore(7).encode()),
        CommitE2Msg::OpenDiff(7)
    );
}

#[test]
fn multiline_commit_input_editing_contract() {
    let mut composer = CommitComposerState::new();
    assert_eq!(composer.desired_height_px(), COMPOSER_MIN_HEIGHT_PX);
    assert!(composer.push_text("feat: initial", 10));
    assert_eq!(composer.text(), "feat: initial");

    // 10 lines cap at COMPOSER_MAX_HEIGHT_PX (8 lines = 172px).
    let ten_lines = (0..10)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    composer.replace_all(&ten_lines, 20);
    assert_eq!(composer.desired_height_px(), COMPOSER_MAX_HEIGHT_PX);

    // Amend preserves unsent new draft losslessly.
    composer.replace_all("draft message", 30);
    composer.toggle_amend(Some("old head msg"), 40);
    assert!(composer.amend);
    assert_eq!(composer.text(), "old head msg");
    composer.toggle_amend(None, 50);
    assert!(!composer.amend);
    assert_eq!(composer.text(), "draft message");

    // Typing cancels active AI task immediately.
    let (handle, flag) = AiCommitTaskHandle::start();
    composer.ai_task = Some(handle);
    let _ = composer.push_text("!", 60);
    assert!(flag.load(std::sync::atomic::Ordering::Acquire));
    assert!(composer.ai_task.is_none());

    // Subject soft ruler & AI 64 KiB cap & 20-entry history bound.
    composer.replace_all(&"a".repeat(75), 70);
    let (len, warns, over) = composer.subject_ruler();
    assert_eq!(len, 75);
    assert!(warns && over);
    assert_eq!(
        CommitComposerState::clamp_ai_context(&"x".repeat(MAX_AI_DIFF_CONTEXT_BYTES + 100)).len(),
        MAX_AI_DIFF_CONTEXT_BYTES
    );
    for idx in 0..(MAX_MESSAGE_HISTORY + 5) {
        composer.record_history(&format!("msg {idx}"));
    }
    assert_eq!(composer.message_history.len(), MAX_MESSAGE_HISTORY);
}

#[test]
fn changelist_isolation_and_persistence() {
    let dir = std::env::temp_dir().join(format!("kode-e2-cl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut store = ChangelistStore::new();
    let cl_a = store.create("Feature A", true);
    let cl_b = store.create("Feature B", false);
    assert!(store.move_path("src/a.rs", &cl_a));
    assert!(store.move_path("src/b.rs", &cl_b));
    store.set_mode(CommitPanelMode::Changelist);
    store
        .save_atomic(&dir)
        .unwrap_or_else(|e| panic!("save changelists failed: {e}"));

    let mut loaded = ChangelistStore::load_or_default(&dir);
    assert_eq!(loaded.mode(), CommitPanelMode::Changelist);
    let dirty: BTreeSet<String> = ["src/b.rs".to_owned()].into_iter().collect();
    loaded.prune_clean_paths(&dirty);
    let list_a = loaded.lists().iter().find(|l| l.id == cl_a).unwrap();
    let list_b = loaded.lists().iter().find(|l| l.id == cl_b).unwrap();
    assert!(list_a.paths.is_empty()); // shell kept alive after commit
    assert!(list_b.paths.contains("src/b.rs")); // isolated from Feature A
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn discard_backup_roundtrip_and_cap() {
    let base = std::env::temp_dir().join(format!("kode-e2-backup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let wt = base.join("wt");
    let git_dir = base.join("git_dir");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::create_dir_all(&git_dir).unwrap();
    let target = wt.join("file.txt");
    let mut store = DiscardBackupStore::new(&git_dir);
    let mut last_id = String::new();
    for i in 0..25_u64 {
        let content = format!("version-{i}\n");
        std::fs::write(&target, &content).unwrap();
        let manifest = store
            .backup_files(&wt, &["file.txt".to_owned()], 1_000 + i)
            .unwrap();
        last_id = manifest.id;
    }
    let retained = store.list_backup_ids().unwrap();
    assert_eq!(retained.len(), MAX_DISCARD_BACKUPS);
    std::fs::write(&target, "corrupted").unwrap();
    assert_eq!(store.restore_backup(&wt, &last_id).unwrap(), 1);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "version-24\n");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn diverged_banner_real_actions_and_push_preview() {
    for msg in [
        CommitE2Msg::DivergedRebase,
        CommitE2Msg::DivergedMerge,
        CommitE2Msg::DivergedForceConfirm,
        CommitE2Msg::DivergedCancel,
    ] {
        assert_eq!(CommitE2Msg::decode(msg.encode()), msg);
    }

    let preview = OutgoingRepoPreview {
        repo_id: RepoId::new(1),
        label: "kode".to_owned(),
        remote: "origin".to_owned(),
        local_branch: "feat".to_owned(),
        remote_branch: "feat".to_owned(),
        needs_set_upstream: true,
        diverged: true,
        force_with_lease: false,
        skip: false,
        commits: vec![OutgoingCommitItem {
            oid: "abcdef1234".to_owned(),
            short_oid: "abcdef1".to_owned(),
            subject: "feat: test".to_owned(),
            author: "dev".to_owned(),
            time_label: "now".to_owned(),
        }],
    };
    let summary = summarize_push_previews(std::slice::from_ref(&preview));
    assert_eq!(summary.total_commits, 1);
    assert_eq!(summary.needs_upstream_count, 1);
    assert!(summary.has_diverged);
    assert_eq!(
        plan_push_execution(&preview),
        PushExecutionPlan::BlockedDiverged
    );
    let mut confirmed = preview;
    confirmed.force_with_lease = true;
    assert_eq!(
        plan_push_execution(&confirmed),
        PushExecutionPlan::Push {
            remote: "origin".to_owned(),
            refspec: "feat:feat".to_owned(),
            set_upstream: true,
            force_with_lease: true,
        }
    );
}

#[test]
fn undo_last_commit_guard_and_partial_staged_actions() {
    assert_eq!(
        plan_undo_last_commit(kode_git::UndoCommitInputs {
            is_unborn: true,
            ..kode_git::UndoCommitInputs::default()
        }),
        UndoLastCommitPlan::Hidden
    );
    assert_eq!(
        plan_undo_last_commit(kode_git::UndoCommitInputs {
            has_parent: true,
            has_upstream: true,
            ..kode_git::UndoCommitInputs::default()
        }),
        UndoLastCommitPlan::Hidden
    );
    assert!(matches!(
        plan_undo_last_commit(kode_git::UndoCommitInputs {
            ahead_of_upstream: 1,
            ..kode_git::UndoCommitInputs::default()
        }),
        UndoLastCommitPlan::RootCommitDisabled { .. }
    ));
    assert_eq!(
        plan_undo_last_commit(kode_git::UndoCommitInputs {
            has_parent: true,
            ahead_of_upstream: 2,
            has_upstream: true,
            has_partial_staging: true,
            ..kode_git::UndoCommitInputs::default()
        }),
        UndoLastCommitPlan::SoftResetHeadParent {
            preserve_partial_staging: true,
        }
    );
    assert_eq!(
        CommitE2Msg::decode(CommitE2Msg::CommitStagedOnly.encode()),
        CommitE2Msg::CommitStagedOnly
    );
    assert_eq!(
        CommitE2Msg::decode(CommitE2Msg::SwitchToStagingAndCommit.encode()),
        CommitE2Msg::SwitchToStagingAndCommit
    );

    let mut drawers = CommitDrawersState {
        hover_commit_oid: Some("deadbeef".to_owned()),
        hover_started_ms: Some(100),
        ..CommitDrawersState::default()
    };
    assert!(!drawers.tick_hover(150));
    assert!(drawers.tick_hover(100 + HOVER_CARD_OPEN_MS));
    assert!(drawers.hover_card_visible);
}

#[test]
fn composer_placeholder_refreshes_preserving_text() {
    use kpui::kit::MultilineTextInput;
    let mut composer = CommitComposerState::new();
    let expected = MultilineTextInput::new("draft msg")
        .with_placeholder(crate::workbench_app::i18n::tr("git-commit-placeholder"));
    composer.input = MultilineTextInput::new("draft msg").with_placeholder("STALE_PLACEHOLDER");
    composer.refresh_placeholder();
    assert_eq!(composer.text(), "draft msg");
    assert_eq!(composer.input, expected);
}
