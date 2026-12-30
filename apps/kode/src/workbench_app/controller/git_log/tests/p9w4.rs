// @author kongweiguang

//! Phase 9 W4 regression tests: true async prefetch fences, anchor stability, retry, and visuals.

use std::time::{Duration, Instant};

use kode_git::{GitLogFilter, GraphPaginator};
use kpui::prelude::{NodeKey, Px, StateMask};

use super::{TempRepo, new_session, subtree_texts};
use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::controller::GitLogController;
use crate::workbench_app::messages::{G3Command, WorkbenchMsg};
use crate::workbench_app::shell_state::PanelId;
use crate::workbench_app::theme::UiTheme;

fn repo_with_history(name: &str, commits: usize) -> TempRepo {
    let temp = TempRepo::new(name);
    for i in 1..=commits {
        temp.write("log.txt", &format!("v{i}\n"));
        temp.commit(&format!("hist-commit-{i:02}"));
    }
    temp
}

#[test]
fn scroll_prefetch_is_non_blocking_dedupes_and_preserves_top_anchor() {
    let temp = repo_with_history("p9w4-prefetch", 45);
    let mut controller = GitLogController::new(temp.dir.clone());
    controller.set_paginator_for_test(GraphPaginator::new(GitLogFilter::default(), 30));
    controller
        .refresh()
        .unwrap_or_else(|error| panic!("refresh failed: {error}"));
    assert_eq!(controller.paginator.commits().len(), 30);

    controller.graph_scroll_offset = 25;
    let wake = AsyncWakeHandle::default();
    controller.set_wake_handle(wake.clone());
    let started = Instant::now();
    for _ in 0..11 {
        controller.scroll_graph(1);
    }
    let scrolled_offset = controller.graph_scroll_offset;
    let top_oid = controller.paginator.commits()[scrolled_offset].oid.clone();
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "scroll-triggered prefetch must return immediately"
    );
    assert_eq!(
        controller.paginator.commits().len(),
        30,
        "UI thread must not mutate paginator before worker completes"
    );
    assert_eq!(
        controller.async_git.load_more_spawn_count, 1,
        "rapid wheel scrolling must dedupe to one in-flight request"
    );
    assert!(controller.async_git.load_more_in_flight.is_some());
    assert!(controller.has_async_git_in_flight());

    let polled = controller.drain_async_git_until_idle(Duration::from_secs(5));
    assert!(polled.changed);
    assert!(wake.take(), "worker completion must wake the host");
    assert!(controller.paginator.commits().len() > 30);
    assert_eq!(
        controller.graph_scroll_offset, scrolled_offset,
        "appending must not jump the visible top row"
    );
    assert_eq!(controller.paginator.commits()[scrolled_offset].oid, top_oid);
    assert!(!controller.async_git.load_more_failed);
}

#[test]
fn stale_prefetch_after_filter_generation_change_is_discarded() {
    let temp = repo_with_history("p9w4-stale", 45);
    let mut controller = GitLogController::new(temp.dir.clone());
    controller.set_paginator_for_test(GraphPaginator::new(GitLogFilter::default(), 30));
    controller
        .refresh()
        .unwrap_or_else(|error| panic!("refresh failed: {error}"));
    controller.graph_scroll_offset = 25;
    controller.scroll_graph(1);
    assert!(controller.async_git.load_more_in_flight.is_some());

    controller
        .set_text_filter("hist-commit-01")
        .unwrap_or_else(|error| panic!("filter change failed: {error}"));
    let generation = controller.filter_generation;
    assert!(generation > 0);
    let _ = controller.drain_async_git_until_idle(Duration::from_secs(5));
    assert!(
        controller.paginator.commits().len() <= 1,
        "stale page from the previous filter generation must be discarded"
    );
    assert!(
        controller
            .paginator
            .commits()
            .iter()
            .all(|commit| commit.subject.contains("hist-commit-01")),
        "only the new filtered generation may remain visible"
    );
    assert!(!controller.async_git.load_more_failed);
}

#[test]
fn prefetch_failure_sets_retry_state_and_recovers_async() {
    let temp = repo_with_history("p9w4-failure", 45);
    let mut controller = GitLogController::new(temp.dir.clone());
    controller.set_paginator_for_test(GraphPaginator::new(GitLogFilter::default(), 30));
    controller
        .refresh()
        .unwrap_or_else(|error| panic!("refresh failed: {error}"));
    let git_dir = temp.dir.join(".git");
    let hidden_git = temp.dir.join(".git-p9w4-off");
    std::fs::rename(&git_dir, &hidden_git)
        .unwrap_or_else(|error| panic!("hide .git failed: {error}"));

    controller
        .load_more()
        .unwrap_or_else(|error| panic!("failure dispatch failed: {error}"));
    let _ = controller.drain_async_git_until_idle(Duration::from_secs(5));
    assert!(controller.git_log_projection().load_more_failed);
    assert!(controller.async_git.load_more_in_flight.is_none());

    std::fs::rename(&hidden_git, &git_dir)
        .unwrap_or_else(|error| panic!("restore .git failed: {error}"));
    controller
        .load_more()
        .unwrap_or_else(|error| panic!("retry dispatch failed: {error}"));
    let _ = controller.drain_async_git_until_idle(Duration::from_secs(5));
    assert!(!controller.git_log_projection().load_more_failed);
    assert!(controller.async_git.load_more_in_flight.is_none());
    assert!(controller.paginator.commits().len() > 30);
}

#[test]
fn graph_pane_steady_state_has_no_load_more_button_and_uses_outlined_ref_pills() {
    let temp = repo_with_history("p9w4-visual", 3);
    temp.git(&["branch", "topic/one"]);
    temp.git(&["tag", "v1.0.0"]);
    let mut session = new_session(&temp.dir);
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|error| panic!("open Git panel failed: {error}"));
    session.dispatch_message(WorkbenchMsg::G3(G3Command::GitLogRefresh)).unwrap_or_else(|e| panic!("refresh failed: {e}"));
    session.controller.borrow_mut().git_log_mut().drain_async_git_until_idle(Duration::from_secs(10));
    session.dispatch_message(WorkbenchMsg::G3(G3Command::GitLogToggleOptions)).ok();
    session.dispatch_message(WorkbenchMsg::G3(G3Command::GitLogToggleOptions)).ok();

    let texts = subtree_texts(&session, NodeKey::from_str("kode/git_log/root"));
    let load_more = crate::workbench_app::i18n::tr("git-log-load-more");
    let loading_more = crate::workbench_app::i18n::tr("git-log-loading-more");
    let retry = crate::workbench_app::i18n::tr("git-log-load-more-failed");
    for forbidden in [&load_more, &loading_more, &retry] {
        assert!(
            !texts.iter().any(|text| text.contains(forbidden.as_str())),
            "steady state must not emit '{forbidden}'"
        );
    }

    let handle = session
        .controller
        .borrow()
        .git_log()
        .paginator
        .commits()
        .first()
        .map(|commit| commit.handle)
        .unwrap_or_else(|| panic!("missing first commit"));
    // Winc renders right-aligned soft-tinted borderless ref pills (`child(4)`), solid accent for HEAD.
    let pill_key = NodeKey::from_str("kode/git_log/root")
        .child(5)
        .child(20)
        .child(100 + handle.raw())
        .child(4)
        .child(1);
    let style = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.bottom)
        .and_then(|slots| slots.iter().find(|slot| slot.key == pill_key))
        .map(|slot| slot.style)
        .unwrap_or_else(|| panic!("missing ref pill slot at {pill_key:?}"));
    let theme = session
        .runtime
        .state()
        .unwrap_or_else(|error| panic!("state read failed: {error}"))
        .0
        .shell
        .theme;
    let palette = if theme == UiTheme::Light {
        UiTheme::Light.palette()
    } else {
        UiTheme::Dark.palette()
    };
    let resolved = session
        .runtime
        .style_table()
        .resolve(style, StateMask::NONE, &palette)
        .unwrap_or_else(|error| panic!("resolve ref pill failed: {error}"));
    let expected_fill = if theme == UiTheme::Light {
        theme.colors().card_elevated
    } else {
        kpui::types::Color::from_rgba8_unpremultiplied(0x33, 0x35, 0x38, 0xFF)
    };
    assert_eq!(
        resolved.background(),
        expected_fill,
        "HEAD ref pill uses subtle dark/light bordered fill"
    );
    assert_eq!(
        resolved.border_widths().bottom,
        Px(1.0),
        "ref pills use crisp 1px border"
    );
    assert_eq!(resolved.corner_radii().top_left, Px(4.0));
}

#[test]
fn bottom_header_active_tab_uses_flat_three_pixel_accent_underline() {
    let temp = repo_with_history("p9w4-header", 1);
    let mut session = new_session(&temp.dir);
    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Git))
        .unwrap_or_else(|error| panic!("open Git panel failed: {error}"));
    let legacy_blue = kpui::types::Color::from_rgba8_unpremultiplied(0x35, 0x74, 0xF0, 0xFF);
    let log_tab = NodeKey::from_str("kode/bottom").child(2).child(3);

    for preset_idx in [None, Some(3), Some(5), Some(9), Some(11)] {
        if let Some(idx) = preset_idx {
            session
                .dispatch_message(WorkbenchMsg::SettingsH3(
                    crate::workbench_app::messages::settings_h3::SettingsH3Action::SetThemePreset(
                        idx,
                    )
                    .encode(),
                ))
                .unwrap_or_else(|error| panic!("switch theme preset {idx} failed: {error}"));
        }
        let style = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.bottom)
            .and_then(|slots| slots.iter().find(|slot| slot.key == log_tab))
            .map(|slot| slot.style)
            .unwrap_or_else(|| panic!("missing active Log subtab"));
        let theme = session
            .runtime
            .state()
            .unwrap_or_else(|error| panic!("state read failed: {error}"))
            .0
            .shell
            .theme;
        let palette = if theme == UiTheme::Light {
            UiTheme::Light.palette()
        } else {
            UiTheme::Dark.palette()
        };
        let resolved = session
            .runtime
            .style_table()
            .resolve(style, StateMask::NONE, &palette)
            .unwrap_or_else(|error| panic!("resolve header tab failed: {error}"));
        assert_eq!(
            resolved.background(),
            kpui::types::Color::TRANSPARENT,
            "active bottom tab must be flat, not a solid blue box"
        );
        assert_eq!(resolved.border_widths().bottom, Px(3.0));
        let expected_accent = if let Some(idx) = preset_idx {
            crate::workbench_app::theme::theme_colors_for_preset(
                crate::theme::KodeThemeId::ALL[idx as usize],
            )
            .accent
        } else {
            theme.colors().accent
        };
        assert_eq!(resolved.border_color(), expected_accent);
        assert_ne!(
            resolved.border_color(),
            legacy_blue,
            "bottom header tab underline must follow theme.accent instead of hardcoded #3574F0"
        );
    }
}
