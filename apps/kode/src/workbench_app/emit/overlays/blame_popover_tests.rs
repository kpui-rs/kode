// @author kongweiguang
#![deny(unsafe_code)]

//! Unit, multi-repo, WCAG AA, and live headless UI tests for the interactive Git Blame popover.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_git::{BlameLineInfo, DiffCompareMode, DiffViewLayout};
use kpui::platform::PlatformCommand;
use kpui::prelude::{HeadlessHost, Px, Rect, SemanticRole, Size, WindowId};

use super::*;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::editor::blame_gutter::{
    age_shade_color, blame_hover_color, is_dark_surface, uncommitted_tint_color,
};
use crate::workbench_app::emit::editor::blame_ui::resolve_active_blame_target;
use crate::workbench_app::emit::overlays::gutter_menu::try_reduce_gutter_menu_op;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::PanelId;
use crate::workbench_app::theme::UiTheme;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kode-w56-blame-{label}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn run_git(dir: &Path, args: &[&str], author: &str, email: &str) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", author)
        .env("GIT_AUTHOR_EMAIL", email)
        .env("GIT_COMMITTER_NAME", author)
        .env("GIT_COMMITTER_EMAIL", email)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn init_two_commit_repo(dir: &Path, rel_file: &str) -> (String, String) {
    let full = dir.join(rel_file);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
    }
    run_git(dir, &["init", "-b", "main"], "Alice Dev", "alice@example.com");
    fs::write(&full, "pub fn one() -> i32 { 1 }\n").unwrap_or_else(|e| panic!("w1: {e}"));
    run_git(dir, &["add", rel_file], "Alice Dev", "alice@example.com");
    run_git(dir, &["commit", "--quiet", "-m", "feat: initial line"], "Alice Dev", "alice@example.com");
    let oid1 = run_git(dir, &["rev-parse", "HEAD"], "Alice Dev", "alice@example.com");
    fs::write(&full, "pub fn one() -> i32 { 1 }\npub fn two() -> i32 { 2 }\n").unwrap_or_else(|e| panic!("w2: {e}"));
    run_git(dir, &["add", rel_file], "Bob Eng", "bob@example.com");
    run_git(dir, &["commit", "--quiet", "-m", "feat: add second line"], "Bob Eng", "bob@example.com");
    let oid2 = run_git(dir, &["rev-parse", "HEAD"], "Bob Eng", "bob@example.com");
    (oid1, oid2)
}

fn blame_entry(oid_hex: &str, author: &str, time: i64, summary: &str) -> BlameLineInfo {
    let oid = kode_git::parse_commit_oid(oid_hex)
        .unwrap_or_else(|e| panic!("oid: {e}"));
    BlameLineInfo {
        oid,
        author: Arc::from(author),
        author_time_secs: time,
        summary: Arc::from(summary),
    }
}

#[test]
fn popover_clamps_strictly_inside_status_bar_safe_viewport() {
    let vp = Size::new(Px(900.0), Px(600.0));
    let safe_h = status_bar_safe_viewport(vp).height.0;
    for h in [BLAME_POPOVER_HEIGHT_COMMITTED_PX, BLAME_POPOVER_HEIGHT_UNCOMMITTED_PX] {
        let size = Size::new(Px(BLAME_POPOVER_WIDTH_PX), Px(h));
        for anchor in [
            Rect::from_xywh(0.0, 0.0, 176.0, 22.0),
            Rect::from_xywh(880.0, 590.0, 176.0, 22.0),
            Rect::from_xywh(f32::NAN, f32::INFINITY, 10.0, 10.0),
        ] {
            let origin = clamp_blame_popover_origin(anchor, size, vp);
            assert!(origin.x.0 >= DEFAULT_POPOVER_MARGIN_PX - 0.01);
            assert!(origin.y.0 >= DEFAULT_POPOVER_MARGIN_PX - 0.01);
            assert!(origin.x.0 + BLAME_POPOVER_WIDTH_PX <= vp.width.0 - DEFAULT_POPOVER_MARGIN_PX + 0.01);
            assert!(origin.y.0 + h <= safe_h - DEFAULT_POPOVER_MARGIN_PX + 0.01);
        }
    }
}

#[test]
fn headless_overlay_emits_menu_card_items_and_uncommitted_disabled_state() {
    let root = temp_dir("a11y");
    let (oid1, _) = init_two_commit_repo(&root, "main.rs");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &WorkbenchSettings::default(),
        host,
        &root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let h0 = blame_popover_impact_hash(&st.0.shell);
        assert_eq!(h0, 0);
        st.0.shell.w6.git_gutter_sync.set_blame_popover(Some(BlamePopoverState {
            line_number: 1,
            anchor_rect: Rect::from_xywh(60.0, 120.0, 176.0, 22.0),
            repo_root: Some(root.clone()),
            repo_rel_path: "main.rs".to_owned(),
            display_path: "main.rs".to_owned(),
            info: blame_entry(&oid1, "Alice Dev", 1_798_588_800, "feat: initial line"),
        }));
        assert_ne!(blame_popover_impact_hash(&st.0.shell), 0);
    }
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("frame committed: {e}"));
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let a11y: Vec<(SemanticRole, String)> = slots
        .iter()
        .enumerate()
        .filter_map(|(i, _)| {
            kernel
                .committed_a11y(session.scopes.overlay, i as u32)
                .map(|(r, n)| (r, n.to_owned()))
        })
        .collect();
    assert!(a11y.iter().any(|(r, _)| *r == SemanticRole::Region), "missing scrim Region: {a11y:?}");
    assert!(a11y.iter().any(|(r, _)| *r == SemanticRole::Menu), "missing popover Menu: {a11y:?}");
    let menu_items: Vec<&String> = a11y
        .iter()
        .filter_map(|(r, n)| (*r == SemanticRole::MenuItem).then_some(n))
        .collect();
    assert_eq!(menu_items.len(), 3, "expected 3 action rows: {menu_items:?}");

    // Uncommitted line displays "Not Committed Yet" and disables all 3 commit action items.
    let _ = slots;
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        st.0.shell.w6.git_gutter_sync.set_blame_popover(Some(BlamePopoverState {
            line_number: 2,
            anchor_rect: Rect::from_xywh(60.0, 142.0, 176.0, 22.0),
            repo_root: Some(root.clone()),
            repo_rel_path: "main.rs".to_owned(),
            display_path: "main.rs".to_owned(),
            info: BlameLineInfo::uncommitted(),
        }));
    }
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("frame uncommitted: {e}"));
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.overlay).unwrap_or(&[]);
    let mut disabled_items = 0_usize;
    let mut saw_uncommitted_text = false;
    for (i, slot) in slots.iter().enumerate() {
        if let Some((SemanticRole::MenuItem, _, value, _)) =
            kernel.committed_a11y_meta(session.scopes.overlay, i as u32)
            && value == Some("disabled")
        {
            disabled_items += 1;
        }
        if let Some(txt) = kernel.committed_text(session.scopes.overlay, slot)
            && txt.contains("Not Committed Yet")
        {
            saw_uncommitted_text = true;
        }
    }
    assert_eq!(disabled_items, 3, "all 3 uncommitted actions must be disabled");
    assert!(saw_uncommitted_text, "expected Not Committed Yet label in popover");

    drop(session);
    let _ = fs::remove_dir_all(&root);
}

fn open_test_popover(state: &mut WorkbenchState, root: &Path, line: u64, info: BlameLineInfo) {
    open_blame_popover(
        state,
        BlamePopoverState {
            line_number: line,
            anchor_rect: Rect::from_xywh(60.0, 120.0, 176.0, 22.0),
            repo_root: Some(root.to_path_buf()),
            repo_rel_path: "main.rs".to_owned(),
            display_path: "main.rs".to_owned(),
            info,
        },
    );
}

#[test]
fn popover_actions_copy_reveal_diff_and_handle_uncommitted_fallback() {
    let root = temp_dir("actions");
    let (oid1, oid2) = init_two_commit_repo(&root, "main.rs");
    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("main.rs").unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.controller.borrow_mut().git_log_mut().refresh().unwrap_or_else(|e| panic!("refresh: {e}"));
    let child_info = blame_entry(&oid2, "Bob Eng", 1_798_588_800, "feat: add second line");

    // 1. Copy Revision Number emits clipboard command + Success toast.
    open_test_popover(&mut state, &root, 2, child_info.clone());
    assert!(try_reduce_gutter_menu_op(&mut state, BlamePopoverAction::CopyRevisionNumber.raw()));
    assert!(!is_blame_popover_open(&state));
    assert!(state.pending_commands.iter().any(|cmd| matches!(
        cmd, PlatformCommand::SetClipboardText { text } if text == &oid2
    )));
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| t.severity == ToastSeverity::Success && t.body.contains(&oid2[..7])));

    // 2. Show Commit in Git Log opens bottom Git panel and selects commit.
    open_test_popover(&mut state, &root, 2, child_info.clone());
    assert!(try_reduce_gutter_menu_op(&mut state, BlamePopoverAction::ShowCommitInGitLog.raw()));
    assert!(state.shell.bottom.open);
    assert_eq!(state.shell.bottom.active, PanelId::Git);
    assert!(state.controller.borrow().git_log().selected_handle_for_ui().is_some());

    // 3. Show Diff opens Side-by-Side CommitVsParent diff for both child and root commit.
    open_test_popover(&mut state, &root, 2, child_info);
    assert!(try_reduce_gutter_menu_op(&mut state, BlamePopoverAction::ShowDiff.raw()));
    let (diff_path, diff_mode) = state
        .controller
        .borrow()
        .git_log()
        .active_diff_target()
        .unwrap_or_else(|| panic!("expected active diff"));
    assert_eq!(diff_path, "main.rs");
    assert_eq!(state.controller.borrow().git_log().diff_layout(), DiffViewLayout::SideBySide);
    assert!(matches!(diff_mode, DiffCompareMode::CommitVsParent { commit, parent: Some(p) } if commit.as_str() == oid2 && p.as_str() == oid1));

    // Root commit works cleanly with parent: None.
    open_test_popover(&mut state, &root, 1, blame_entry(&oid1, "Alice Dev", 1_798_588_800, "feat: initial line"));
    assert!(try_reduce_gutter_menu_op(&mut state, BlamePopoverAction::ShowDiff.raw()));
    assert!(matches!(
        state.controller.borrow().git_log().active_diff_target().map(|(_, m)| m),
        Some(DiffCompareMode::CommitVsParent { commit, parent: None }) if commit.as_str() == oid1
    ));

    // Uncommitted action emits Error toast gracefully.
    open_test_popover(&mut state, &root, 3, BlameLineInfo::uncommitted());
    assert!(try_reduce_gutter_menu_op(&mut state, BlamePopoverAction::ShowDiff.raw()));
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(toasts.iter().any(|t| t.severity == ToastSeverity::Error));

    drop(state);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn multi_repo_blame_targets_owning_sub_repo_for_all_actions() {
    let ws = temp_dir("multirepo");
    let repo_a = ws.join("repo-a");
    let repo_b = ws.join("repo-b");
    let (_a1, _a2) = init_two_commit_repo(&repo_a, "src/a.rs");
    let (b1, b2) = init_two_commit_repo(&repo_b, "src/b.rs");

    let mut wb = KodeWorkbench::new(&ws).unwrap_or_else(|e| panic!("wb: {e}"));
    let repos = kode_git::discover_workspace_repos(&ws, kode_git::DEFAULT_REPO_SCAN_DEPTH);
    assert_eq!(repos.len(), 2, "expected 2 discovered sub-repos");
    let b_idx = repos
        .iter()
        .position(|r| r.name == "repo-b")
        .unwrap_or_else(|| panic!("missing repo-b"));
    wb.set_discovered_repos_for_test(repos, Some(0));
    wb.open_file("repo-b/src/b.rs").unwrap_or_else(|e| panic!("open repo-b file: {e}"));

    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);
    state.shell.w6.git_multi = state
        .controller
        .borrow()
        .git_multi_ui_snapshot(&state.shell.w6.git_multi);

    let target = resolve_active_blame_target(&state).unwrap_or_else(|| panic!("expected target"));
    assert_eq!(target.repo_rel_path, "src/b.rs");
    assert_eq!(target.display_path, "repo-b/src/b.rs");
    assert_eq!(
        fs::canonicalize(&target.repo_root).ok(),
        fs::canonicalize(&repo_b).ok(),
        "blame must target repo-b rather than workspace root"
    );

    // Show Diff against repo-b succeeds with repo-relative path.
    open_blame_popover(
        &mut state,
        BlamePopoverState {
            line_number: 2,
            anchor_rect: Rect::from_xywh(60.0, 120.0, 176.0, 22.0),
            repo_root: Some(target.repo_root.clone()),
            repo_rel_path: target.repo_rel_path.clone(),
            display_path: target.display_path.clone(),
            info: blame_entry(&b2, "Bob Eng", 1_798_588_800, "feat: add second line"),
        },
    );
    assert!(try_reduce_blame_popover_op(&mut state, BlamePopoverAction::ShowDiff.raw()));
    assert!(matches!(
        state.controller.borrow().git_log().active_diff_target(),
        Some((p, DiffCompareMode::CommitVsParent { commit, parent: Some(par) }))
            if p == "src/b.rs" && commit.as_str() == b2 && par.as_str() == b1
    ));

    // Show Commit in Git Log targets repo-b index.
    open_blame_popover(
        &mut state,
        BlamePopoverState {
            line_number: 2,
            anchor_rect: Rect::from_xywh(60.0, 120.0, 176.0, 22.0),
            repo_root: Some(target.repo_root),
            repo_rel_path: target.repo_rel_path,
            display_path: target.display_path,
            info: blame_entry(&b2, "Bob Eng", 1_798_588_800, "feat: add second line"),
        },
    );
    assert!(try_reduce_blame_popover_op(&mut state, BlamePopoverAction::ShowCommitInGitLog.raw()));
    assert_eq!(state.shell.w6.git_multi.log_filter_repo_index, Some(b_idx));

    drop(state);
    let _ = fs::remove_dir_all(&ws);
}

fn srgb_lin(c: u8) -> f32 {
    let s = f32::from(c) / 255.0;
    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

fn lum(c: kpui::types::Color) -> f32 {
    let [r, g, b, _] = c.to_rgba8_premul();
    0.2126 * srgb_lin(r) + 0.7152 * srgb_lin(g) + 0.0722 * srgb_lin(b)
}

fn blend(fg: kpui::types::Color, bg: kpui::types::Color) -> kpui::types::Color {
    let [fr, fg_g, fb, fa] = fg.to_rgba8_premul();
    let [br, bg_g, bb, _] = bg.to_rgba8_premul();
    let inv = 1.0 - f32::from(fa) / 255.0;
    kpui::types::Color::from_rgba8_unpremultiplied(
        (f32::from(fr) + f32::from(br) * inv).round().min(255.0) as u8,
        (f32::from(fg_g) + f32::from(bg_g) * inv).round().min(255.0) as u8,
        (f32::from(fb) + f32::from(bb) * inv).round().min(255.0) as u8,
        255,
    )
}

fn contrast(a: kpui::types::Color, b: kpui::types::Color) -> f32 {
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[test]
fn wcag_aa_contrast_holds_across_dark_and_light_blame_and_popover() {
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let c = theme.colors();
        let dark = is_dark_surface(c);
        for bucket in 0..5_u8 {
            let bg = blend(age_shade_color(bucket, dark, c), c.card);
            assert!(contrast(c.text_muted, bg) >= 4.5, "{theme:?} bucket {bucket} muted");
            assert!(contrast(c.text_body, bg) >= 4.5, "{theme:?} bucket {bucket} body");
        }
        let ubg = blend(uncommitted_tint_color(dark, c), c.card);
        assert!(contrast(c.text_body, ubg) >= 4.5, "{theme:?} uncommitted body");
        let hbg = blame_hover_color(c);
        assert!(contrast(c.text_muted, hbg) >= 4.5, "{theme:?} hover muted");
        assert!(contrast(c.text_body, hbg) >= 4.5, "{theme:?} hover body");
        assert!(contrast(c.text_body, c.popup) >= 4.5, "{theme:?} popup body");
        assert!(contrast(c.text_muted, c.popup) >= 4.5, "{theme:?} popup muted");
        assert!(contrast(c.text_dim, c.popup) >= 4.5, "{theme:?} popup dim");
        assert!(contrast(c.accent, c.popup) >= 4.5, "{theme:?} popup accent");
    }
}
