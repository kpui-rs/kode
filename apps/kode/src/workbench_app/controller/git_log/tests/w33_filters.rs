// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 33 unit tests verifying all 4 interactive Git Log filter popovers end-to-end.

use std::process::Command;

use super::{TempRepo, subtree_texts};
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::controller::git_log::filters::current_epoch_secs;
use crate::workbench_app::emit::bottom::git_log::log_models::{
    DatePreset, GitLogFilterDropdown, format_epoch_iso_utc, format_filter_chip_label,
    top_level_folder,
};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::PanelId;
use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

fn commit_as(repo: &TempRepo, author: &str, email: &str, epoch_secs: i64, msg: &str) {
    let iso = format_epoch_iso_utc(epoch_secs);
    let status = Command::new("git")
        .current_dir(&repo.dir)
        .args(["add", "-A"])
        .status()
        .unwrap_or_else(|e| panic!("git add failed: {e}"));
    assert!(status.success());
    let output = Command::new("git")
        .current_dir(&repo.dir)
        .env("GIT_AUTHOR_NAME", author)
        .env("GIT_AUTHOR_EMAIL", email)
        .env("GIT_AUTHOR_DATE", &iso)
        .env("GIT_COMMITTER_NAME", author)
        .env("GIT_COMMITTER_EMAIL", email)
        .env("GIT_COMMITTER_DATE", &iso)
        .args(["commit", "-m", msg])
        .output()
        .unwrap_or_else(|e| panic!("git commit failed: {e}"));
    assert!(
        output.status.success(),
        "git commit failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn date_presets_filter_commits_live_across_24h_7d_30d_and_all() {
    let now = current_epoch_secs();
    let temp = TempRepo::new("w33-date-presets");

    temp.write("src/a.rs", "v1\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 60 * 86_400, "60d ago");
    temp.write("src/b.rs", "v2\n");
    commit_as(&temp, "Bob", "bob@example.invalid", now - 15 * 86_400, "15d ago");
    temp.write("crates/c.rs", "v3\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 3 * 86_400, "3d ago");
    temp.write("apps/d.rs", "v4\n");
    commit_as(&temp, "Carol", "carol@example.invalid", now - 2 * 3_600, "2h ago");

    let mut controller = GitLogController::new(temp.dir.clone());
    assert_eq!(controller.git_log_projection().commits.len(), 4);
    assert_eq!(controller.active_date_preset(), DatePreset::All);

    // Last 24 hours -> only "2h ago"
    controller
        .select_date_preset(DatePreset::Last24Hours)
        .unwrap_or_else(|e| panic!("24h preset failed: {e}"));
    let v24 = controller.git_log_projection();
    assert_eq!(v24.active_date_preset, DatePreset::Last24Hours);
    assert_eq!(v24.active_filter_count, 1);
    assert_eq!(v24.commits.len(), 1);
    assert_eq!(v24.commits[0].subject, "2h ago");

    // Last 7 days -> "2h ago" + "3d ago"
    controller
        .select_date_preset(DatePreset::Last7Days)
        .unwrap_or_else(|e| panic!("7d preset failed: {e}"));
    let v7 = controller.git_log_projection();
    assert_eq!(v7.active_date_preset, DatePreset::Last7Days);
    assert_eq!(v7.commits.len(), 2);

    // Last 30 days -> "2h ago" + "3d ago" + "15d ago"
    controller
        .select_date_preset(DatePreset::Last30Days)
        .unwrap_or_else(|e| panic!("30d preset failed: {e}"));
    let v30 = controller.git_log_projection();
    assert_eq!(v30.active_date_preset, DatePreset::Last30Days);
    assert_eq!(v30.commits.len(), 3);

    // All -> clears date filter and restores all 4 commits
    controller
        .select_date_preset(DatePreset::All)
        .unwrap_or_else(|e| panic!("all preset failed: {e}"));
    let vall = controller.git_log_projection();
    assert_eq!(vall.active_date_preset, DatePreset::All);
    assert_eq!(vall.active_filter_count, 0);
    assert_eq!(vall.commits.len(), 4);
}

#[test]
fn user_author_cache_survives_filtering_and_resets_cleanly() {
    let now = current_epoch_secs();
    let temp = TempRepo::new("w33-user-cache");

    temp.write("src/one.rs", "1\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 300, "alice commit");
    temp.write("src/two.rs", "2\n");
    commit_as(&temp, "Bob", "bob@example.invalid", now - 200, "bob commit");
    temp.write("src/three.rs", "3\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 100, "alice second");

    let mut controller = GitLogController::new(temp.dir.clone());
    assert_eq!(controller.git_log_projection().commits.len(), 3);
    assert_eq!(
        controller.git_log_projection().filter_candidates.authors,
        vec!["Alice".to_owned(), "Bob".to_owned()]
    );

    // Selecting Bob filters to 1 commit while keeping Alice selectable in the User popover.
    controller
        .select_author_filter(Some("Bob".to_owned()))
        .unwrap_or_else(|e| panic!("author filter failed: {e}"));
    let filtered = controller.git_log_projection();
    assert_eq!(filtered.commits.len(), 1);
    assert_eq!(filtered.commits[0].author, "Bob");
    assert_eq!(filtered.active_filter_count, 1);
    assert!(filtered.filter_candidates.authors.contains(&"Alice".to_owned()));
    assert!(filtered.filter_candidates.authors.contains(&"Bob".to_owned()));

    // Clear restores all 3 commits.
    controller
        .select_author_filter(None)
        .unwrap_or_else(|e| panic!("clear author failed: {e}"));
    assert_eq!(controller.git_log_projection().commits.len(), 3);
    assert_eq!(controller.active_filter_count(), 0);
}

#[test]
fn branch_head_and_paths_top_level_folders_filter_commits_live() {
    let now = current_epoch_secs();
    let temp = TempRepo::new("w33-branch-paths");

    temp.write("crates/lib.rs", "base\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 300, "base crates");
    temp.git(&["checkout", "-b", "feature/popovers"]);
    temp.write("apps/main.rs", "feat\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 200, "feature apps");
    temp.git(&["checkout", "main"]);
    temp.write("docs/guide.md", "doc\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 100, "main docs");

    assert_eq!(top_level_folder("apps/kode/src/main.rs"), Some("apps".to_owned()));
    assert_eq!(top_level_folder("Cargo.toml"), None);

    let mut controller = GitLogController::new(temp.dir.clone());
    assert_eq!(controller.git_log_projection().commits.len(), 3);

    // HEAD filter shows only commits reachable from main (2 commits).
    controller
        .select_branch_dropdown(Some("HEAD".to_owned()))
        .unwrap_or_else(|e| panic!("HEAD filter failed: {e}"));
    let head_view = controller.git_log_projection();
    assert_eq!(head_view.commits.len(), 2);
    assert_eq!(head_view.filter.branch.as_deref(), Some("HEAD"));
    assert!(head_view.filter_candidates.local_branches.contains(&"main".to_owned()));
    assert!(head_view.filter_candidates.local_branches.contains(&"feature/popovers".to_owned()));

    // Clear branch, filter by top-level folder "apps".
    controller
        .select_branch_dropdown(None)
        .unwrap_or_else(|e| panic!("clear branch failed: {e}"));
    controller
        .select_path_filter(Some("apps".to_owned()))
        .unwrap_or_else(|e| panic!("path filter failed: {e}"));
    let path_view = controller.git_log_projection();
    assert_eq!(path_view.commits.len(), 1);
    assert_eq!(path_view.commits[0].subject, "feature apps");

    // Verify top-level folder extraction surfaced "docs" from HEAD commit details.
    controller
        .clear_filters()
        .unwrap_or_else(|e| panic!("clear filters failed: {e}"));
    let cleared = controller.git_log_projection();
    assert_eq!(cleared.commits.len(), 3);
    assert!(cleared.filter_candidates.repo_paths.contains(&"docs".to_owned()));
    assert_eq!(
        format_filter_chip_label(&tr("git-filter-date"), Some(&tr("git-date-7d")), false),
        format!("{}: {} \u{25be}", tr("git-filter-date"), tr("git-date-7d"))
    );
}

fn assert_popover_contains(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    dim: GitLogFilterDropdown,
    expected_item: &str,
) {
    let overlay_root = NodeKey::from_str("kode/git_log/dropdown_overlay");
    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .toggle_filter_dropdown(dim);
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild frame failed for {dim:?}: {e}"));
    let texts = subtree_texts(session, overlay_root);
    assert!(
        texts.contains(&expected_item.to_owned()),
        "missing '{expected_item}' in popover {dim:?}; texts={texts:?}"
    );
}

#[test]
fn all_four_filter_popovers_render_and_dismiss_via_escape_in_headless_runtime() {
    let temp = TempRepo::new("w33-runtime-popovers");
    temp.write("src/lib.rs", "pub fn x() {}\n");
    commit_as(
        &temp,
        "Alice",
        "alice@example.invalid",
        current_epoch_secs() - 600,
        "seed commit",
    );

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &temp.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|e| panic!("open Git panel failed: {e}"));
    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .refresh()
        .unwrap_or_else(|e| panic!("refresh failed: {e}"));

    for (dim, expected_item) in [
        (GitLogFilterDropdown::Branch, tr("git-filter-all-branches")),
        (GitLogFilterDropdown::Author, tr("git-filter-all-users")),
        (GitLogFilterDropdown::Date, tr("git-date-24h")),
        (GitLogFilterDropdown::Path, tr("git-filter-all-paths")),
    ] {
        assert_popover_contains(&mut session, dim, &expected_item);
        session
            .controller
            .borrow_mut()
            .git_log_mut()
            .close_filter_dropdown();
    }

    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .select_date_preset(DatePreset::Last7Days)
        .unwrap_or_else(|e| panic!("select date preset failed: {e}"));
    assert_popover_contains(
        &mut session,
        GitLogFilterDropdown::Date,
        &tr("git-filter-clear-action"),
    );

    let _ = session.dispatch_message(WorkbenchMsg::CloseOverlays);
    assert_eq!(
        session.controller.borrow().git_log().active_filter_dropdown(),
        GitLogFilterDropdown::None
    );

    session
        .controller
        .borrow_mut()
        .git_log_mut()
        .clear_filters()
        .unwrap_or_else(|e| panic!("clear filters failed: {e}"));
    assert_eq!(session.controller.borrow().git_log().active_filter_count(), 0);
    assert_eq!(
        session.controller.borrow().git_log().active_date_preset(),
        DatePreset::All
    );
}

#[test]
fn async_date_preset_reload_preserves_rows_while_loading_and_filters_accurately() {
    use std::time::Duration;
    let now = current_epoch_secs();
    let temp = TempRepo::new("w34-async-date-reload");
    temp.write("src/old.rs", "pub fn old() {}\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 60 * 86_400, "sixty days ago");
    temp.write("src/mid.rs", "pub fn mid() {}\n");
    commit_as(&temp, "Bob", "bob@example.invalid", now - 15 * 86_400, "fifteen days ago");
    temp.write("src/week.rs", "pub fn week() {}\n");
    commit_as(&temp, "Alice", "alice@example.invalid", now - 3 * 86_400, "three days ago");
    temp.write("src/fresh.rs", "pub fn fresh() {}\n");
    commit_as(&temp, "Carol", "carol@example.invalid", now - 2, "two seconds ago");

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &temp.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|e| panic!("open Git panel failed: {e}"));
    {
        let mut wb = session.controller.borrow_mut();
        wb.git_log_mut().refresh().unwrap_or_else(|e| panic!("refresh failed: {e}"));
        assert_eq!(wb.git_log().git_log_projection().commits.len(), 4);
    }

    for (preset, expected_len) in [
        (DatePreset::Last24Hours, 1),
        (DatePreset::Last7Days, 2),
        (DatePreset::Last30Days, 3),
        (DatePreset::All, 4),
    ] {
        let prev_len = session.controller.borrow().git_log().git_log_projection().commits.len();
        session
            .dispatch_message(WorkbenchMsg::W9(
                crate::workbench_app::messages::git_log_lsp::W9Msg::GitLogSelectDatePreset(
                    preset.raw(),
                ),
            ))
            .unwrap_or_else(|e| panic!("select {preset:?} failed: {e}"));
        // Must NOT flash an empty list while the async reload is in flight.
        let in_flight = session.controller.borrow().git_log().git_log_projection();
        assert_eq!(
            in_flight.commits.len(),
            prev_len,
            "selecting {preset:?} must keep prior commits visible while reloading"
        );
        assert_eq!(in_flight.active_date_preset, preset);

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let changed = session.controller.borrow_mut().poll_async_services();
            let proj = session.controller.borrow().git_log().git_log_projection();
            if !proj.loading && changed {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let after = session.controller.borrow().git_log().git_log_projection();
        assert!(!after.loading, "{preset:?} reload still loading");
        assert_eq!(
            after.commits.len(),
            expected_len,
            "expected {expected_len} commits for {preset:?}, filter={:?}, error={:?}",
            after.filter,
            after.last_error,
        );
        assert_eq!(after.active_date_preset, preset);
    }
}

#[test]
fn typing_inside_user_and_paths_popovers_applies_on_enter_and_esc_closes() {
    use kpui::platform::PlatformEvent;
    use std::rc::Rc;
    use std::time::Duration;
    use crate::workbench_app::input::handle_platform_event;
    use crate::workbench_app::messages::WorkbenchState;

    let now = current_epoch_secs();
    let temp = TempRepo::new("w34-popover-typing");
    temp.write("crates/alpha.rs", "pub fn a() {}\n");
    commit_as(&temp, "Alice Wonderland", "alice@example.invalid", now - 200, "alice change");
    temp.write("apps/beta.rs", "pub fn b() {}\n");
    commit_as(&temp, "Bob Builder", "bob@example.invalid", now - 100, "bob change");

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        host,
        &temp.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    session.controller.borrow_mut().git_log_mut().refresh().unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(Rc::clone(&session.controller), WindowId::INVALID);

    let type_str = |st: &mut WorkbenchState, s: &str| {
        for ch in s.chars() {
            assert!(handle_platform_event(
                st,
                &PlatformEvent::TextInput {
                    window: WindowId::INVALID,
                    text: ch.to_string(),
                    from_ime: false,
                },
            ));
        }
    };
    let wait_reload = |st: &mut WorkbenchState| {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let changed = st.controller.borrow_mut().poll_async_services();
            if !st.controller.borrow().git_log().git_log_projection().loading && changed {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    // Open User popover, type arbitrary substring "wonder", press Enter.
    state.controller.borrow_mut().git_log_mut().toggle_filter_dropdown(GitLogFilterDropdown::Author);
    type_str(&mut state, "wonder");
    assert_eq!(state.controller.borrow().git_log().filter_popover_query(), "wonder");
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x0D, pressed: true, modifiers: 0 },
    ));
    wait_reload(&mut state);
    let by_author = state.controller.borrow().git_log().git_log_projection();
    assert_eq!(by_author.active_dropdown, GitLogFilterDropdown::None);
    assert_eq!(by_author.commits.len(), 1);
    assert_eq!(by_author.commits[0].subject, "alice change");

    // Clear, open Paths popover, type "apps", press Enter.
    state.controller.borrow_mut().git_log_mut().clear_filters_async();
    wait_reload(&mut state);
    state.controller.borrow_mut().git_log_mut().toggle_filter_dropdown(GitLogFilterDropdown::Path);
    type_str(&mut state, "apps");
    assert_eq!(state.controller.borrow().git_log().filter_popover_query(), "apps");
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x0D, pressed: true, modifiers: 0 },
    ));
    wait_reload(&mut state);
    let by_path = state.controller.borrow().git_log().git_log_projection();
    assert_eq!(by_path.commits.len(), 1);
    assert_eq!(by_path.commits[0].subject, "bob change");

    // Open Paths popover again, type partial text, verify Escape closes and clears draft.
    state.controller.borrow_mut().git_log_mut().toggle_filter_dropdown(GitLogFilterDropdown::Path);
    type_str(&mut state, "tmp");
    assert!(handle_platform_event(
        &mut state,
        &PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x1B, pressed: true, modifiers: 0 },
    ));
    assert_eq!(state.controller.borrow().git_log().active_filter_dropdown(), GitLogFilterDropdown::None);
    assert_eq!(state.controller.borrow().git_log().filter_popover_query(), "");
}
