// @author kongweiguang

//! Wave 9 unit tests: Virtual Row 0 fencing, 8-lane graph, 4 filter dropdowns, rail, and commit menu.

use kode_git::{DiffCompareMode, RepoOpState, StageCheckState};

use super::super::context_menu::{CommitMenuExecution, validate_reset_guard};
use super::TempRepo;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::emit::bottom::git_log::log_models::{
    CommitMenuAction, DatePreset, DestructiveResetGuard, GitLogFilterDropdown, RepoOpBannerModel,
    VIRTUAL_UNCOMMITTED_HANDLE, VirtualUncommittedFile, VirtualUncommittedRow,
};
use crate::workbench_app::emit::bottom::git_log::{RailActionTarget, rail_icon_specs};
use crate::workbench_app::messages::G3Command;

#[test]
fn winc_ten_icon_rail_has_three_groups_and_live_details_toggle() {
    let specs = rail_icon_specs();
    assert_eq!(specs.len(), 10);
    let groups: Vec<u8> = specs.iter().map(|s| s.group).collect();
    assert_eq!(groups, vec![0, 0, 0, 0, 0, 1, 1, 2, 2, 2]);
    for (idx, spec) in specs.iter().enumerate() {
        assert!(!spec.tooltip.is_empty(), "rail slot {idx} needs a tooltip");
    }
    assert_eq!(specs[0].target, RailActionTarget::G3(G3Command::GitLogRefresh));
    assert_eq!(specs[1].target, RailActionTarget::G3(G3Command::GitLogFetch));
    assert_eq!(specs[2].target, RailActionTarget::CompareWorktree);
    assert_eq!(specs[3].target, RailActionTarget::CherryPick);
    assert_eq!(specs[4].target, RailActionTarget::G3(G3Command::GitLogToggleOptions));
    assert_eq!(specs[5].target, RailActionTarget::G3(G3Command::GitLogToggleTreeCollapse));
    assert_eq!(specs[6].target, RailActionTarget::DetailsToggle);
    assert_eq!(specs[7].target, RailActionTarget::G3(G3Command::GitLogLocateHead));
    assert_eq!(specs[8].target, RailActionTarget::G3(G3Command::GitLogExpandAll));
    assert_eq!(specs[9].target, RailActionTarget::G3(G3Command::GitLogCollapseAll));
}

#[test]
fn virtual_row_zero_fences_repo_gen_and_yields_diff_requests() {
    let temp = TempRepo::new("w9-virtual-row");
    temp.write("alpha.txt", "v1\n");
    temp.write("beta.txt", "v1\n");
    temp.commit("initial");

    let mut controller = GitLogController::new(temp.dir.clone());
    assert!(controller.virtual_uncommitted().is_none());
    assert!(controller.select_virtual_uncommitted().is_err());

    let gen_before = controller.repo_gen();
    temp.write("alpha.txt", "v2\n");
    temp.write("gamma.txt", "new untracked\n");
    temp.git(&["add", "beta.txt"]);
    temp.write("beta.txt", "v1\n");
    controller
        .refresh()
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));
    let gen_after = controller.repo_gen();
    assert!(gen_after > gen_before);

    let row = controller
        .virtual_uncommitted()
        .unwrap_or_else(|| panic!("expected Virtual Row 0"));
    assert_eq!(row.summary_label(), crate::workbench_app::i18n::tr("git-uncommitted-label"));
    assert_eq!(row.total_files, 2);
    assert_eq!(row.unstaged_count, 1);
    assert_eq!(row.untracked_count, 1);
    assert_eq!(row.count_badge(), "2");

    // Clicking Virtual Row 0 via sentinel handle routes cleanly.
    controller
        .select_commit(VIRTUAL_UNCOMMITTED_HANDLE)
        .unwrap_or_else(|e| panic!("select virtual row failed: {e}"));
    assert!(controller.is_virtual_row_selected());

    // Valid repo_gen yields working-tree diff request; stale gen is rejected.
    let req = controller
        .virtual_row_diff_request(0, gen_after)
        .unwrap_or_else(|e| panic!("diff request failed: {e}"));
    assert_eq!(req.repo_gen, gen_after);
    assert_eq!(req.compare_mode, DiffCompareMode::IndexVsWorktree);
    assert!(controller.virtual_row_diff_request(0, gen_before).is_err());

    // Verify staged-only files request `HeadVsIndex` and conflicts show `!` badge.
    let staged_row = VirtualUncommittedRow::from_files(
        42,
        vec![
            VirtualUncommittedFile {
                path: "staged.rs".to_owned(),
                badge: "M",
                stage_state: StageCheckState::FullyStaged,
                is_untracked: false,
                is_deleted: false,
                is_conflict: false,
            },
            VirtualUncommittedFile {
                path: "conf.rs".to_owned(),
                badge: "!",
                stage_state: StageCheckState::Conflict,
                is_untracked: false,
                is_deleted: false,
                is_conflict: true,
            },
        ],
    )
    .unwrap_or_else(|| panic!("expected non-empty virtual row"));
    assert_eq!(staged_row.count_badge(), "2 (1!)");
    assert_eq!(
        staged_row.diff_request_for(0).map(|r| r.compare_mode),
        Some(DiffCompareMode::HeadVsIndex)
    );
    assert_eq!(staged_row.conflict_paths(), vec!["conf.rs".to_owned()]);
}

#[test]
fn ten_lane_graph_caps_overflow_and_projects_lane_cells() {
    let mut commits = Vec::new();
    for idx in 0..12_usize {
        commits.push((format!("c_{idx}"), vec![format!("p_{idx}")]));
    }
    let layouts = kode_git::compute_commit_graph_lanes(&commits);
    assert_eq!(layouts.len(), 12);
    for (idx, layout) in layouts.iter().enumerate() {
        assert!((layout.active_lanes as usize) <= kode_git::MAX_VISIBLE_LANES);
        let cells = crate::workbench_app::emit::bottom::git_log::lane_cells_for_row(
            layout,
            layout.active_lanes as usize,
        );
        assert_eq!(cells.len(), layout.active_lanes as usize);
        if idx >= kode_git::MAX_VISIBLE_LANES {
            assert!(layout.overflowed);
            assert_eq!(layout.node_lane, 9);
            assert_eq!(
                cells[9],
                crate::workbench_app::emit::bottom::git_log::LaneCellKind::Dot {
                    color_index: layout.color_index,
                    overflow_marker: true,
                }
            );
        }
    }
}

#[test]
fn four_filter_dropdowns_toggle_select_and_clear_filters_reset_all() {
    let temp = TempRepo::new("w9-filters");
    temp.write("src/a.rs", "fn a() {}\n");
    temp.commit("commit alpha");
    temp.git(&["checkout", "-b", "feature/ui"]);
    temp.write("src/b.rs", "fn b() {}\n");
    temp.commit("commit beta");

    let mut controller = GitLogController::new(temp.dir.clone());
    assert_eq!(
        controller.active_filter_dropdown(),
        GitLogFilterDropdown::None
    );

    // Toggle open, switch, toggle closed.
    controller.toggle_filter_dropdown(GitLogFilterDropdown::Branch);
    assert_eq!(
        controller.active_filter_dropdown(),
        GitLogFilterDropdown::Branch
    );
    controller.toggle_filter_dropdown(GitLogFilterDropdown::Author);
    assert_eq!(
        controller.active_filter_dropdown(),
        GitLogFilterDropdown::Author
    );
    controller.toggle_filter_dropdown(GitLogFilterDropdown::Author);
    assert_eq!(
        controller.active_filter_dropdown(),
        GitLogFilterDropdown::None
    );

    // Candidate builder surfaces branch, author, date presets, and path candidates.
    let view = controller.git_log_projection();
    assert!(view.filter_candidates.branches.contains(&"main".to_owned()));
    assert!(
        view.filter_candidates
            .authors
            .contains(&"Kode Fix G3".to_owned())
    );
    assert_eq!(view.filter_candidates.date_presets.len(), 5);
    assert_eq!(
        DatePreset::ALL.map(DatePreset::label),
        [
            crate::workbench_app::i18n::tr("git-date-all"),
            crate::workbench_app::i18n::tr("git-date-today"),
            crate::workbench_app::i18n::tr("git-date-7d"),
            crate::workbench_app::i18n::tr("git-date-30d"),
            crate::workbench_app::i18n::tr("git-date-1y"),
        ]
    );

    // Apply all 4 filter dimensions + query, then verify `clear_filters()` resets everything.
    controller
        .select_branch_dropdown(Some("feature/ui".to_owned()))
        .unwrap_or_else(|e| panic!("branch filter failed: {e}"));
    controller
        .select_author_filter(Some("Kode Fix G3".to_owned()))
        .unwrap_or_else(|e| panic!("author filter failed: {e}"));
    controller
        .select_date_preset(DatePreset::Last30Days)
        .unwrap_or_else(|e| panic!("date filter failed: {e}"));
    controller
        .select_path_filter(Some("src/b.rs".to_owned()))
        .unwrap_or_else(|e| panic!("path filter failed: {e}"));
    controller
        .set_text_filter("beta")
        .unwrap_or_else(|e| panic!("text filter failed: {e}"));
    assert_eq!(controller.active_filter_count(), 5);

    controller.toggle_filter_dropdown(GitLogFilterDropdown::Path);
    controller
        .clear_filters()
        .unwrap_or_else(|e| panic!("clear_filters failed: {e}"));
    assert_eq!(controller.active_filter_count(), 0);
    assert_eq!(
        controller.active_filter_dropdown(),
        GitLogFilterDropdown::None
    );
    assert!(!controller.is_virtual_row_selected());
}

#[test]
fn commit_context_menu_guards_destructive_reset_with_backup() {
    let temp = TempRepo::new("w9-menu");
    temp.write("shared.txt", "base\n");
    temp.commit("base commit");
    let base_oid = temp.git(&["rev-parse", "HEAD"]).trim().to_owned();
    temp.write("shared.txt", "main change\n");
    temp.commit("main commit");

    let mut controller = GitLogController::new(temp.dir.clone());
    let first_handle = controller.git_log_projection().commits[0].handle;

    controller
        .open_commit_menu(first_handle)
        .unwrap_or_else(|e| panic!("open menu failed: {e}"));
    let copied = controller
        .execute_commit_menu_action(CommitMenuAction::CopyHash)
        .unwrap_or_else(|e| panic!("copy hash failed: {e}"));
    assert!(matches!(
        copied,
        CommitMenuExecution::CopiedToClipboard {
            label: "git-copy-hash-label", ..
        }
    ));

    controller
        .open_commit_menu(first_handle)
        .unwrap_or_else(|e| panic!("open menu failed: {e}"));
    let copied_msg = controller
        .execute_commit_menu_action(CommitMenuAction::CopyMessage)
        .unwrap_or_else(|e| panic!("copy message failed: {e}"));
    assert!(matches!(
        copied_msg,
        CommitMenuExecution::CopiedToClipboard {
            label: "git-copy-msg-label",
            ..
        }
    ));

    temp.write("shared.txt", "dirty local edit\n");
    temp.write("scratch.txt", "keep untracked\n");
    controller
        .refresh()
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));
    let base_handle = controller
        .git_log_projection()
        .commits
        .iter()
        .find(|c| c.oid.as_str() == base_oid)
        .map(|c| c.handle)
        .unwrap_or_else(|| panic!("base commit not found"));
    controller
        .open_commit_menu(base_handle)
        .unwrap_or_else(|e| panic!("open menu failed: {e}"));
    let needs_confirm = controller
        .execute_commit_menu_action(CommitMenuAction::ResetHard)
        .unwrap_or_else(|e| panic!("reset hard preflight failed: {e}"));
    match needs_confirm {
        CommitMenuExecution::NeedsDestructiveConfirm(g) => {
            assert_eq!(g.affected_paths, vec!["shared.txt".to_owned()]);
            assert_eq!(g.untracked_paths, vec!["scratch.txt".to_owned()]);
            assert!(g.backup_note.contains("refs/kode-backup/reset-"));
        }
        other => panic!("expected NeedsDestructiveConfirm, got {other:?}"),
    }
    let completed = controller
        .confirm_destructive_reset()
        .unwrap_or_else(|e| panic!("confirm reset failed: {e}"));
    assert!(matches!(completed, CommitMenuExecution::Completed { .. }));
    assert!(controller.has_async_git_in_flight());
    let _ = controller.drain_async_git_until_idle(std::time::Duration::from_secs(20));
    let refs_out = temp.git(&["for-each-ref", "refs/kode-backup"]);
    assert!(refs_out.contains("refs/kode-backup/reset-"));
    assert_eq!(temp.git(&["rev-parse", "HEAD"]).trim(), base_oid);
}

#[test]
fn async_git_ops_return_immediately_and_signal_wake_handle() {
    let temp = TempRepo::new("w9-async-wake");
    temp.write("a.txt", "hello\n");
    temp.commit("initial");

    let mut controller = GitLogController::new(temp.dir.clone());
    let wake = crate::fixture::host::AsyncWakeHandle::default();
    controller.set_wake_handle(wake.clone());
    let _ = controller.drain_async_git_until_idle(std::time::Duration::from_secs(20));
    let _ = wake.take();

    let started = std::time::Instant::now();
    controller
        .fetch()
        .unwrap_or_else(|e| panic!("async fetch failed to dispatch: {e}"));
    assert!(
        started.elapsed() < std::time::Duration::from_millis(50),
        "fetch must dispatch without blocking the controller thread"
    );
    assert!(controller.has_async_git_in_flight());

    let polled = controller.drain_async_git_until_idle(std::time::Duration::from_secs(20));
    assert!(polled.changed);
    assert!(wake.take(), "completed async git job must notify AsyncWakeHandle");
    assert!(!controller.has_async_git_in_flight());
    let notices = controller.take_async_notices();
    assert!(!notices.is_empty());
}

#[test]
fn reset_guard_and_repo_op_banner_state_machine() {
    let guard = DestructiveResetGuard {
        target_oid: "0123456789abcdef".to_owned(),
        short_oid: "0123456".to_owned(),
        repo_gen: 1,
        affected_paths: vec!["shared.txt".to_owned()],
        untracked_paths: vec!["scratch.txt".to_owned()],
        backup_note: "backup".to_owned(),
        confirmed: false,
    };
    assert!(validate_reset_guard(&guard, 1).is_err());
    let mut confirmed_guard = guard;
    confirmed_guard.confirmed = true;
    assert!(validate_reset_guard(&confirmed_guard, 2).is_err());
    assert!(validate_reset_guard(&confirmed_guard, 1).is_ok());

    assert!(RepoOpBannerModel::from_repo_state(RepoOpState::Normal, Vec::new()).is_none());
    let conflict_banner =
        RepoOpBannerModel::from_repo_state(RepoOpState::CherryPick, vec!["a.rs".to_owned()])
            .unwrap_or_else(|| panic!("expected conflict banner"));
    assert!(!conflict_banner.can_continue);
    assert!(conflict_banner.can_abort);
    let resolved_banner = RepoOpBannerModel::from_repo_state(RepoOpState::CherryPick, Vec::new())
        .unwrap_or_else(|| panic!("expected resolved banner"));
    assert!(resolved_banner.can_continue);
    assert!(resolved_banner.can_abort);
}

#[test]
fn ensure_loaded_dispatches_initial_git_log_asynchronously() {
    let temp = TempRepo::new("async-init-log");
    temp.write("hello.txt", "hello\n");
    temp.commit("initial commit");

    let mut controller = GitLogController::new_lazy(temp.dir.clone(), None);
    let repo = kode_git::GitCliRepo::open(&temp.dir).ok();
    controller.set_repo_and_service(repo, None);
    let wake = crate::fixture::host::AsyncWakeHandle::default();
    controller.set_wake_handle(wake.clone());
    let _ = wake.take();
    assert!(controller.refs.is_empty());
    assert!(controller.paginator.commits().is_empty());

    let started = std::time::Instant::now();
    controller.ensure_loaded();
    assert!(
        started.elapsed() < std::time::Duration::from_millis(50),
        "ensure_loaded must return immediately without blocking the UI thread"
    );
    assert!(controller.has_async_git_in_flight());

    let polled = controller.drain_async_git_until_idle(std::time::Duration::from_secs(20));
    assert!(polled.changed);
    assert!(wake.take(), "async initial load must signal AsyncWakeHandle");
    assert!(!controller.has_async_git_in_flight());
    assert!(!controller.paginator.commits().is_empty());
    assert!(!controller.refs.is_empty());
}

#[test]
fn stale_initial_load_does_not_overwrite_manual_refresh() {
    let temp = TempRepo::new("stale-init-log");
    temp.write("a.txt", "v1\n");
    temp.commit("commit one");

    let mut controller = GitLogController::new_lazy(temp.dir.clone(), None);
    let repo = kode_git::GitCliRepo::open(&temp.dir).ok();
    controller.set_repo_and_service(repo, None);
    controller.ensure_loaded();

    // Advance HEAD and run a synchronous manual refresh before draining the in-flight init load.
    temp.write("b.txt", "v2\n");
    temp.commit("commit two");
    controller
        .refresh()
        .unwrap_or_else(|e| panic!("manual refresh failed: {e}"));
    let refreshed_count = controller.paginator.commits().len();
    assert!(refreshed_count >= 2);

    let polled = controller.drain_async_git_until_idle(std::time::Duration::from_secs(20));
    let _ = polled;
    assert_eq!(controller.paginator.commits().len(), refreshed_count);
    assert!(!controller.async_git.initial_load_in_flight);
}

#[test]
fn loading_state_tracks_async_init_resumes_deferred_request_and_clears_on_error() {
    let temp = TempRepo::new("gitlog-loading-state");
    temp.write("hello.txt", "hello\n");
    temp.commit("initial commit");

    // 1. User opens Git Log before background `.git` discovery returns.
    let mut controller = GitLogController::new_lazy(temp.dir.clone(), None);
    let initial_view = controller.git_log_projection();
    assert!(!initial_view.available);
    assert!(!initial_view.loading);

    controller.ensure_loaded();
    assert!(controller.async_git.load_requested);
    assert!(!controller.async_git.initial_load_in_flight);

    // 2. Startup hydration supplies shared service with `repo: None` (matching startup.rs:158).
    let dirs = kode_git::resolve_git_dirs(&temp.dir)
        .unwrap_or_else(|e| panic!("resolve_git_dirs failed: {e}"));
    let service = std::sync::Arc::new(kode_git::SharedGitService::new(
        kode_git::RepoId::new(1),
        dirs,
    ));
    controller.set_repo_and_service(None, Some(service));
    assert!(!controller.async_git.load_requested);
    let loading_view = controller.git_log_projection();
    assert!(loading_view.loading, "must project loading=true while initial load runs");
    assert!(!loading_view.available);

    // 3. Completing async load flips `available=true, loading=false`.
    let _ = controller.drain_async_git_until_idle(std::time::Duration::from_secs(20));
    let ready_view = controller.git_log_projection();
    assert!(!ready_view.loading);
    assert!(ready_view.available);
    assert!(!ready_view.commits.is_empty());

    // 4. Failing async load on a non-Git dir clears `loading` so UI never spins forever.
    let non_git = temp.dir.parent().unwrap_or(&temp.dir).join(format!(
        "kode-non-git-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&non_git).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let mut failing = GitLogController::new_lazy(non_git.clone(), None);
    failing.spawn_initial_load_async();
    assert!(failing.git_log_projection().loading);
    let _ = failing.drain_async_git_until_idle(std::time::Duration::from_secs(20));
    assert!(!failing.git_log_projection().loading && !failing.git_log_projection().available);
    let _ = std::fs::remove_dir_all(&non_git);

    // 5. Verify both en-US and zh-CN bundles resolve distinct `git-log-loading` placeholders.
    let en = kode_core::i18n::load_embedded_locale(kode_core::i18n::LocaleId::EnUs).unwrap_or_else(|e| panic!("en-US: {e:?}"));
    let zh = kode_core::i18n::load_embedded_locale(kode_core::i18n::LocaleId::ZhCn).unwrap_or_else(|e| panic!("zh-CN: {e:?}"));
    let mk_ctx = |locale, primary| kode_core::i18n::EvalContext { locale, args: &[], platform: "windows", primary, fallback: &en, debug_missing: false };
    assert_eq!(kode_core::i18n::format_message(&mk_ctx(kode_core::i18n::LocaleId::EnUs, &en), "git-log-loading"), "Loading commit history...");
    assert_eq!(kode_core::i18n::format_message(&mk_ctx(kode_core::i18n::LocaleId::ZhCn, &zh), "git-log-loading"), "正在加载提交历史…");
}

#[test]
fn skeleton_workbench_projects_git_log_loading_during_startup_hydration() {
    let temp = TempRepo::new("gitlog-skeleton-loading");
    let wb = crate::workbench_app::controller::KodeWorkbench::new_skeleton(temp.dir.clone())
        .unwrap_or_else(|e| panic!("new_skeleton failed: {e}"));
    assert!(wb.is_startup_hydrating());
    let view = wb.view_for_viewport(
        kpui::prelude::Size::new(kpui::prelude::Px(1280.0), kpui::prelude::Px(800.0)),
        crate::workbench_app::shell_state::DrawerMode::Split,
    );
    assert!(view.git_log.loading);
    assert!(!view.git_log.available);
}
