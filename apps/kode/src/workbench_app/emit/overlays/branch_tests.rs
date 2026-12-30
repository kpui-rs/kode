// @author kongweiguang
#![deny(unsafe_code)]

//! WP-E5 tests for uncapped fuzzy Branch Picker, Force Delete (`-D`) + worktree protection,
//! Smart Checkout stash round-trip, and Gutter Word-Diff / Blame UI helpers.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_git::{
    GitCliRepo, StashPopOutcome, StashSaveOptions, add_worktree, pop_stash, save_stash,
};
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use super::*;
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::emit::editor::blame_ui::{
    EOL_BLAME_HOVER_DELAY_MS, GUTTER_BLAME_WIDTH_PX, blame_age_intensity, format_inline_eol_blame,
};
use crate::workbench_app::emit::editor::gutter_diff_popup::{
    GUTTER_POPUP_MAX_WIDTH_PX, GUTTER_POPUP_MIN_WIDTH_PX, compute_popup_width_px,
};
use crate::workbench_app::shell_state::SettingsState;

static E5_UI_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) struct UiTempRepo {
    pub(super) root: PathBuf,
    extra: Vec<PathBuf>,
}

impl UiTempRepo {
    pub(super) fn new(label: &str) -> Self {
        let seq = E5_UI_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-wp-e5-ui-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let repo = Self {
            root: dir,
            extra: Vec::new(),
        };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Alice"]);
        repo.git(&["config", "user.email", "alice@example.com"]);
        repo
    }

    pub(super) fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    pub(super) fn write(&self, rel: &str, text: &str) {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        fs::write(&full, text.as_bytes()).unwrap_or_else(|e| panic!("write: {e}"));
    }
}

impl Drop for UiTempRepo {
    fn drop(&mut self) {
        for path in self.extra.drain(..) {
            let _ = fs::remove_dir_all(path);
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn formats_detached_head_and_truncates_long_branch_names() {
    assert_eq!(
        format_detached_head("abcdef1234567890"),
        tr_args(
            "git-branch-detached-at",
            &[("short", ArgValue::Str("abcdef1"))],
        )
    );
    assert_eq!(truncate_branch_name("main", 16), "main");
    assert_eq!(
        truncate_branch_name("feature/very-long-branch-name-here", 16),
        "feature/very-lo…"
    );
}

/// Filters the Git action rows by their localized name and shortcut label.
#[test]
fn branch_action_search_filters_labels_and_shortcuts() {
    assert!(branch_action_matches("commit", "Commit…", "Ctrl+K"));
    assert!(branch_action_matches("shift+k", "Push…", "Ctrl+Shift+K"));
    assert!(!branch_action_matches("update", "Push…", "Ctrl+Shift+K"));
    assert!(tr("git-branch-action-commit").ends_with('…'));
    assert!(tr("git-branch-action-push").ends_with('…'));
    assert!(tr("git-branch-action-new").ends_with('…'));
    assert_eq!(
        tr("git-branch-filter-placeholder"),
        "Search branches, actions, repositories"
    );
    assert_eq!(
        crate::workbench_app::i18n::tr_in(
            kode_core::i18n::LocaleId::ZhCn,
            "git-branch-filter-placeholder"
        ),
        "搜索分支、操作、仓库"
    );
}

/// Exercises the no-cap branch list, fuzzy ranking, shortcuts, and popup geometry.
#[test]
fn branch_picker_no_24_cap_and_fuzzy_rank() {
    assert_eq!(pull_action_label(false), "Pull");
    assert_eq!(pull_action_label(true), "Pull --rebase");
    assert_eq!(BRANCH_PICKER_MIN_WIDTH_PX, 300.0);
    assert_eq!(BRANCH_PICKER_MAX_WIDTH_PX, 360.0);
    assert_eq!(BRANCH_PICKER_MAX_HEIGHT_PX, 520.0);
    assert_eq!(BRANCH_PICKER_RADIUS_PX, 10.0);

    let mut local_owned: Vec<(String, String)> = (0..120)
        .map(|i| (format!("b-{i:03}"), format!("refs/heads/b-{i:03}")))
        .collect();
    local_owned.push((
        "f-e-a-t-other".to_owned(),
        "refs/heads/f-e-a-t-other".to_owned(),
    ));
    local_owned.push(("feature/x".to_owned(), "refs/heads/feature/x".to_owned()));
    let remote_owned: Vec<(String, String)> = (0..80)
        .map(|i| {
            (
                format!("origin/r-{i:03}"),
                format!("refs/remotes/origin/r-{i:03}"),
            )
        })
        .collect();
    let local_refs: Vec<(&str, &str)> = local_owned
        .iter()
        .map(|(n, r)| (n.as_str(), r.as_str()))
        .collect();
    let remote_refs: Vec<(&str, &str)> = remote_owned
        .iter()
        .map(|(n, r)| (n.as_str(), r.as_str()))
        .collect();

    // No 24-row truncation: all 122 local and 80 remote branches are reachable.
    let all_local = rank_branch_ref_indices(&local_refs, "");
    let all_remote = rank_branch_ref_indices(&remote_refs, "");
    assert_eq!(all_local.len(), 122);
    assert_eq!(all_remote.len(), 80);
    let tail_slice = branch_virtual_slice(all_local.len(), 110, 20);
    assert!(
        all_local[tail_slice]
            .iter()
            .any(|&idx| local_refs[idx].0 == "b-119")
    );

    // Contiguous substring `feature/x` strictly outranks non-contiguous `f-e-a-t-other`.
    let ranked = rank_branch_ref_indices(&local_refs, "feat");
    assert_eq!(
        ranked.first().map(|&idx| local_refs[idx].0),
        Some("feature/x")
    );
    assert_eq!(
        ranked.get(1).map(|&idx| local_refs[idx].0),
        Some("f-e-a-t-other")
    );

    // Fallback row when query matches no exact branch name.
    let all_names: Vec<&str> = local_refs
        .iter()
        .chain(remote_refs.iter())
        .map(|(n, _)| *n)
        .collect();
    assert_eq!(
        create_branch_fallback_label_for_names(&all_names, "hotfix/urgent"),
        Some(tr_args(
            "git-branch-create-fallback",
            &[("branch", ArgValue::Str("hotfix/urgent"))],
        ))
    );
    assert_eq!(
        create_branch_fallback_label_for_names(&all_names, "feature/x"),
        None
    );

    // Blame & gutter popup geometry checks.
    assert_eq!(GUTTER_BLAME_WIDTH_PX, 176.0);
    assert_eq!(EOL_BLAME_HOVER_DELAY_MS, 900);
    assert_eq!(compute_popup_width_px(300.0), GUTTER_POPUP_MIN_WIDTH_PX);
    assert_eq!(compute_popup_width_px(900.0), GUTTER_POPUP_MAX_WIDTH_PX);
    assert!(blame_age_intensity(1000, 1000) > blame_age_intensity(0, 365 * 86_400));
    let uncommitted = kode_git::BlameLineInfo::uncommitted();
    assert!(format_inline_eol_blame(&uncommitted, 100).contains("Not Committed Yet"));
}

#[test]
fn force_delete_and_worktree_protection() {
    let mut tmp = UiTempRepo::new("force-del");
    tmp.write("a.txt", "base\n");
    tmp.git(&["add", "-A"]);
    tmp.git(&["commit", "-m", "base"]);
    tmp.git(&["checkout", "-b", "unmerged"]);
    tmp.write("u.txt", "unique\n");
    tmp.git(&["add", "-A"]);
    tmp.git(&["commit", "-m", "unmerged commit"]);
    tmp.git(&["checkout", "main"]);
    let wt_dir = kode_git::default_worktree_sibling_path(&tmp.root, "occupied");
    tmp.extra.push(wt_dir.clone());
    let cli = GitCliRepo::open(&tmp.root).unwrap_or_else(|e| panic!("open repo: {e}"));
    add_worktree(&cli, &wt_dir, "occupied", true).unwrap_or_else(|e| panic!("add wt: {e}"));

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &tmp.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    // Worktree-occupied branch is rejected even with force=true.
    let wt_err = session
        .controller
        .borrow_mut()
        .delete_branch_checked("occupied", true);
    assert!(wt_err.is_err(), "occupied worktree branch must be blocked");

    // Unmerged branch is rejected when force=false, and deleted cleanly with force=true (-D).
    let safe_err = session
        .controller
        .borrow_mut()
        .delete_branch_checked("unmerged", false);
    assert!(safe_err.is_err(), "unmerged branch requires force=true");
    let forced_ok = session
        .controller
        .borrow_mut()
        .delete_branch_checked("unmerged", true);
    assert_eq!(forced_ok.as_deref(), Ok("unmerged"));
}

#[test]
fn smart_checkout_stash_roundtrip() {
    let tmp = UiTempRepo::new("smart-co");
    tmp.write("shared.txt", "base\n");
    tmp.git(&["add", "-A"]);
    tmp.git(&["commit", "-m", "base"]);
    tmp.git(&["checkout", "-b", "topic"]);
    tmp.write("topic_only.txt", "topic\n");
    tmp.git(&["add", "-A"]);
    tmp.git(&["commit", "-m", "topic"]);
    tmp.git(&["checkout", "main"]);

    // Create dirty uncommitted work, then perform Stash -> Checkout -> Pop cleanly.
    tmp.write("shared.txt", "base\ndirty local edit\n");
    let cli = GitCliRepo::open(&tmp.root).unwrap_or_else(|e| panic!("open repo: {e}"));
    let _ = save_stash(
        &cli,
        &StashSaveOptions {
            message: "smart checkout auto-stash".to_owned(),
            include_untracked: true,
            keep_index: false,
        },
    )
    .unwrap_or_else(|e| panic!("auto-stash failed: {e}"));
    tmp.git(&["checkout", "topic"]);
    let popped = pop_stash(&cli, "stash@{0}", false).unwrap_or_else(|e| panic!("pop failed: {e}"));
    assert_eq!(popped, StashPopOutcome::Applied);
    assert!(
        fs::read_to_string(tmp.root.join("shared.txt"))
            .unwrap_or_default()
            .contains("dirty local edit")
    );
    assert!(tmp.root.join("topic_only.txt").is_file());
}

#[test]
fn live_branch_alt_and_scroll_offset_wiring() {
    let tmp = UiTempRepo::new("alt-scroll");
    tmp.write("f.txt", "ok\n");
    tmp.git(&["add", "-A"]);
    tmp.git(&["commit", "-m", "init"]);

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
    let session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &tmp.root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
    let mut state = crate::workbench_app::messages::WorkbenchState::new(
        std::rc::Rc::clone(&session.controller),
        WindowId::INVALID,
    );
    state.shell.open_popup = Some(crate::workbench_app::shell_state::PopupKind::Branch);

    // Alt press/release flips branch_alt_held and pull_action_label live.
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state,
        &kpui::platform::PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x12,
            pressed: true,
            modifiers: 4,
        },
    ));
    assert!(state.shell.w6.branch_alt_held);
    assert_eq!(
        pull_action_label(state.shell.w6.branch_alt_held),
        "Pull --rebase"
    );
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state,
        &kpui::platform::PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x12,
            pressed: false,
            modifiers: 0,
        },
    ));
    assert!(!state.shell.w6.branch_alt_held);
    assert_eq!(pull_action_label(state.shell.w6.branch_alt_held), "Pull");

    // Down/PageDown advance live branch_scroll_offset so branches past index 20 are reachable.
    for _ in 0..3 {
        let _ = crate::workbench_app::input::handle_platform_event(
            &mut state,
            &kpui::platform::PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x22,
                pressed: true,
                modifiers: 0,
            },
        );
    }
    assert_eq!(state.shell.w6.branch_scroll_offset, 30);
    state.shell.w6.branch_popup_scroll = 30;
    let visible = branch_visible_rows(720.0, false);
    let clamped = clamp_branch_popup_scroll(122, visible, state.shell.w6.branch_popup_scroll);
    assert_eq!(clamped, 30);
    let slice = branch_virtual_slice(122, clamped, visible);
    assert_eq!(slice.start, 30);
    assert_eq!(slice.end, (30 + visible).min(122));
}
