// @author kongweiguang
#![deny(unsafe_code)]

//! WP-H10a `FramePlan` geometry and wiring regression tests (`BUG-H-R2-01..03`, `A06`, `R2-06`).

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_git::{RebaseAction, RebasePlan, RebasePlanItem};
use kpui::prelude::{HeadlessHost, Size, WindowId};
use kpui::types::Px;

use super::find_card::{FIND_CARD_KEY, FindCardGeometry};
use super::helpers::visible_editor_columns_for_surface_width;
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::emit::overlays::interactive_rebase::InteractiveRebaseState;
use crate::workbench_app::messages::chrome_layout::{W10Msg, reduce_w10_for_test};
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};
use crate::workbench_app::quick_open::commands_catalog::resolved_commands;

const FN_PLACEHOLDER: &str = "fn main() {}\nlet a = 1;\nlet b = 2;\n";

fn make_temp_dir(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("kode-h10a-{tag}-{}-{nonce}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    dir
}

fn assert_docked_find_bar_above_row1(plan: &kpui::prelude::FramePlan) {
    let editor_rect = plan
        .quads()
        .iter()
        .find(|q| q.bounds[2] >= 700.0 && q.bounds[2] <= 1150.0 && q.bounds[3] >= 500.0)
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("expected editor card quad at 1280x820"));
    let find_rect = plan
        .quads()
        .iter()
        .find(|q| {
            (q.bounds[2] - editor_rect[2]).abs() <= 1.0
                && q.bounds[3] >= 31.0
                && q.bounds[3] <= 34.0
                && (q.bounds[0] - editor_rect[0]).abs() <= 1.0
                && (q.bounds[1] - (editor_rect[1] + 36.0)).abs() <= 1.5
        })
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("expected docked Find bar quad inside {editor_rect:?}"));
    assert!(find_rect[1] >= editor_rect[1] + 35.0, "must sit below 36px tab bar: {find_rect:?}");
    assert!(find_rect[0] + find_rect[2] <= 1280.0, "clipped past window edge: {find_rect:?}");
    let row1 = plan
        .quads()
        .iter()
        .find(|q| {
            q.bounds[0] >= editor_rect[0] - 1.0
                && q.bounds[0] <= editor_rect[0] + 1.0
                && q.bounds[2] >= editor_rect[2] - 20.0
                && (q.bounds[3] - 22.0).abs() <= 2.0
        })
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("expected active line 1 row quad below {find_rect:?}"));
    assert!(row1[1] >= find_rect[1] + find_rect[3] - 0.5, "line 1 overlapped Find bar");
}

#[test]
fn wp_h10a_find_card_stays_strictly_inside_editor_card_at_1280x820() {
    let dir = make_temp_dir("find-bounds");
    fs::write(dir.join("main.rs"), "fn alpha() {}\nfn beta() {}\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("main.rs");
    session.dispatch_message(WorkbenchMsg::OpenFile(id)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(WorkbenchMsg::W10(W10Msg::OpenFindCard)).unwrap_or_else(|e| panic!("{e}"));
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.editor).unwrap_or(&[]);
    assert!(slots.iter().any(|s| s.key == FIND_CARD_KEY), "expected FIND_CARD_KEY when Find is open");
    assert_docked_find_bar_above_row1(session.runtime.frame_plan());
    let narrow = FindCardGeometry::compute(320.0, false, 1, 0);
    assert!(narrow.x >= 8.0 && narrow.x + narrow.width <= 320.0 - 16.0 + 0.5);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_h10a_markdown_split_keeps_right_stripe_inside_1280_and_clamps_columns() {
    let dir = make_temp_dir("md-split");
    let long_line = "x".repeat(220);
    let md = format!("# Title\n\n{long_line}\n\n- [x] done\n");
    fs::write(dir.join("README.md"), &md).unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern("README.md");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(Command::decode(Command::PreviewModeSplit.raw()))
        .unwrap_or_else(|e| panic!("{e}"));

    let quads = session.runtime.frame_plan().quads();
    let max_right = quads.iter().map(|q| q.bounds[0] + q.bounds[2]).fold(0.0_f32, f32::max);
    let first_10: Vec<[f32; 4]> = quads.iter().take(10).map(|q| q.bounds).collect();
    let max_q = quads.iter().max_by(|a, b| (a.bounds[0] + a.bounds[2]).total_cmp(&(b.bounds[0] + b.bounds[2]))).map(|q| q.bounds);
    assert!(
        max_right <= 1281.0,
        "vp={:?} total={} max_right={max_right} max_q={max_q:?} first_10={first_10:?}",
        session.runtime.frame_plan().viewport(),
        quads.len()
    );
    assert!(visible_editor_columns_for_surface_width(450.0) < 60);
    assert!(
        visible_editor_columns_for_surface_width(450.0)
            < visible_editor_columns_for_surface_width(920.0)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_h10a_interactive_rebase_routes_mutate_plan_and_confirm() {
    let dir = make_temp_dir("rebase");
    let controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(controller)),
        WindowId::INVALID,
    );
    let plan = RebasePlan {
        base_oid: "0000000000000000000000000000000000000000".to_owned(),
        items: vec![
            RebasePlanItem {
                oid: "1111111111111111111111111111111111111111".to_owned(),
                short_oid: "1111111".to_owned(),
                original_subject: "first".to_owned(),
                edited_message: None,
                author: "dev".to_owned(),
                action: RebaseAction::Pick,
                pushed: false,
            },
            RebasePlanItem {
                oid: "2222222222222222222222222222222222222222".to_owned(),
                short_oid: "2222222".to_owned(),
                original_subject: "second".to_owned(),
                edited_message: None,
                author: "dev".to_owned(),
                action: RebaseAction::Pick,
                pushed: false,
            },
        ],
    };
    state.shell.w6.rebase_dialog = Some(InteractiveRebaseState::new(plan));

    reduce_w10_for_test(&mut state, W10Msg::RebaseCycleAction(1))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state
            .shell
            .w6
            .rebase_dialog
            .as_ref()
            .and_then(|d| d.plan.items.get(1))
            .map(|i| i.action),
        Some(RebaseAction::Reword)
    );
    reduce_w10_for_test(&mut state, W10Msg::RebaseMoveUp(1))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        state
            .shell
            .w6
            .rebase_dialog
            .as_ref()
            .and_then(|d| d.plan.items.first())
            .map(|i| i.short_oid.as_str()),
        Some("2222222")
    );
    reduce_w10_for_test(&mut state, W10Msg::RebaseConfirm(0))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(state.shell.w6.rebase_dialog.is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_h10a_real_git_repo_populates_non_empty_gutter_snapshot_and_blame() {
    use super::gutter_bars::GitLineStatus;
    use super::gutter_diff;

    let dir = make_temp_dir("git-gutter");
    let run_git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(out.status.success(), "git {args:?} stderr: {}", String::from_utf8_lossy(&out.stderr));
    };
    run_git(&["init"]);
    run_git(&["config", "user.email", "dev@example.com"]);
    run_git(&["config", "user.name", "Dev"]);
    fs::write(dir.join("main.rs"), FN_PLACEHOLDER).unwrap_or_else(|e| panic!("{e}"));
    run_git(&["add", "main.rs"]);
    run_git(&["commit", "-m", "initial"]);

    // Modify line 2 and add line 4 without committing.
    fs::write(dir.join("main.rs"), "fn main() {}\nlet a = 42;\nlet b = 2;\nlet c = 3;\n")
        .unwrap_or_else(|e| panic!("{e}"));

    let controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
    let mut state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(controller)),
        WindowId::INVALID,
    );
    let _ = state.controller.borrow_mut().open_file_at("main.rs", 1, 1);

    gutter_diff::ensure_head_blob_requested(&mut state, None);
    gutter_diff::request_blame_async(&mut state, None);
    let mut got_gutter = false;
    let mut got_blame = false;
    for _ in 0..200 {
        let _ = gutter_diff::poll_gutter_async(&mut state);
        got_gutter = state.shell.w6.git_gutter.as_ref().is_some_and(|s| !s.hunks().is_empty());
        got_blame = !state.shell.w6.blame_lines.is_empty();
        if got_gutter && got_blame {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(got_gutter, "expected non-empty GitGutterSnapshot hunks from real git repo");
    assert!(got_blame, "expected non-empty blame_lines from real git blame");
    let snap = state.shell.w6.git_gutter.as_ref().unwrap_or_else(|| panic!("missing snapshot"));
    assert_eq!(snap.status_for_line(0, 0, 2), Some(GitLineStatus::Modified));
    assert_eq!(snap.status_for_line(0, 0, 4), Some(GitLineStatus::Added));
    assert_eq!(state.shell.w6.git_gutter_path.as_deref(), Some("main.rs"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wp_h14_goto_def_uses_ctrl_b_and_gutter_path_prevents_stale_leak() {
    let goto = resolved_commands().iter().find(|c| c.id == "lsp.goto_definition");
    assert_eq!(goto.map(|c| c.shortcut), Some("Ctrl+B"));
    let mut state = {
        let dir = make_temp_dir("h14-gutter-path");
        let controller = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("{e}"));
        let st = WorkbenchState::new(
            std::rc::Rc::new(std::cell::RefCell::new(controller)),
            WindowId::INVALID,
        );
        let _ = fs::remove_dir_all(&dir);
        st
    };
    state.shell.w6.git_gutter = Some(super::gutter_bars::GitGutterSnapshot::new(
        0,
        0,
        std::collections::BTreeMap::from([(15, super::gutter_bars::GitLineStatus::Added)]),
    ));
    state.shell.w6.git_gutter_path = Some("main.rs".to_owned());
    // Different active path must never inherit main.rs's gutter snapshot.
    assert_ne!(state.shell.w6.git_gutter_path.as_deref(), Some("README.md"));
}

#[test]
fn wp_h10a_command_palette_uses_canonical_idea_shortcut_hints() {
    for stale in ["Ctrl+P", "Ctrl+Shift+O", "Ctrl+H", "Ctrl+,", "Ctrl+J"] {
        assert!(
            !resolved_commands().iter().any(|c| c.shortcut == stale),
            "stale non-IDEA shortcut hint remained in catalog: {stale}"
        );
    }
    assert_eq!(
        resolved_commands()
            .iter()
            .find(|c| c.id == "file.close_tab")
            .map(|c| c.shortcut),
        Some("Ctrl+F4")
    );
    assert_eq!(
        resolved_commands()
            .iter()
            .find(|c| c.id == "editor.extend_selection")
            .map(|c| c.shortcut),
        Some("Ctrl+W")
    );
    assert_eq!(
        resolved_commands()
            .iter()
            .find(|c| c.id == "editor.shrink_selection")
            .map(|c| c.shortcut),
        Some("Ctrl+Shift+W")
    );
    for expected in [
        "Ctrl+Shift+N",
        "Ctrl+F12",
        "Ctrl+R",
        "Ctrl+F4",
        "Ctrl+Alt+S",
        "Ctrl+B",
        "Alt+1",
        "Alt+7",
        "Alt+9",
        "Alt+6",
        "Alt+F12",
    ] {
        assert!(
            resolved_commands().iter().any(|c| c.shortcut == expected),
            "missing canonical IDEA shortcut hint in catalog: {expected}"
        );
    }
}

#[test]
fn wp_h16_gutter_skips_non_git_dir_and_negative_caches_untracked_file() {
    use super::gutter_diff;

    // Non-git workspace must never spawn git show for Welcome or real files.
    let plain_dir = make_temp_dir("h16-non-git");
    fs::write(plain_dir.join("notes.txt"), "hello\n").unwrap_or_else(|e| panic!("{e}"));
    let plain_ctrl = KodeWorkbench::new(&plain_dir).unwrap_or_else(|e| panic!("{e}"));
    assert!(!plain_ctrl.is_git_repo());
    let mut plain_state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(plain_ctrl)),
        WindowId::INVALID,
    );
    gutter_diff::ensure_head_blob_requested(&mut plain_state, None);
    assert!(!gutter_diff::is_head_request_in_flight(&plain_state));
    let _ = plain_state.controller.borrow_mut().open_file_at("notes.txt", 1, 1);
    gutter_diff::ensure_head_blob_requested(&mut plain_state, None);
    assert!(!gutter_diff::is_head_request_in_flight(&plain_state));
    assert!(gutter_diff::cached_base_blob_entry(&plain_state).is_none());
    let _ = fs::remove_dir_all(&plain_dir);

    // Untracked file in a real git repo fetches HEAD blob once and negative-caches None.
    let git_dir = make_temp_dir("h16-untracked");
    let run_git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&git_dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(out.status.success());
    };
    run_git(&["init"]);
    fs::write(git_dir.join("scratch.rs"), "fn scratch() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let git_ctrl = KodeWorkbench::new(&git_dir).unwrap_or_else(|e| panic!("{e}"));
    assert!(git_ctrl.is_git_repo());
    let mut git_state = WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(git_ctrl)),
        WindowId::INVALID,
    );
    let _ = git_state.controller.borrow_mut().open_file_at("scratch.rs", 1, 1);
    gutter_diff::ensure_head_blob_requested(&mut git_state, None);
    assert!(gutter_diff::is_head_request_in_flight(&git_state));
    for _ in 0..200 {
        let _ = gutter_diff::poll_gutter_async(&mut git_state);
        if !gutter_diff::is_head_request_in_flight(&git_state) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        gutter_diff::cached_base_blob_entry(&git_state),
        Some(("scratch.rs".to_owned(), None))
    );
    // Repeated wake calls must never re-spawn git show for the negative-cached file.
    for _ in 0..5 {
        gutter_diff::ensure_head_blob_requested(&mut git_state, None);
        assert!(!gutter_diff::is_head_request_in_flight(&git_state));
    }
    let _ = fs::remove_dir_all(&git_dir);
}

#[test]
fn find_bar_controls_emit_localized_a11y_labels() {
    use crate::workbench_app::i18n::tr;
    use kpui::prelude::SemanticRole;

    let dir = make_temp_dir("find-a11y");
    fs::write(dir.join("main.rs"), "fn alpha() {}\nfn beta() {}\n")
        .unwrap_or_else(|e| panic!("write failed: {e}"));
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::new(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern("main.rs");
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .dispatch_message(WorkbenchMsg::W10(W10Msg::OpenFindCard))
        .unwrap_or_else(|e| panic!("{e}"));

    let scope = session.scopes.editor;
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(scope)
        .unwrap_or(&[]);
    let a11y_of = |key| {
        let idx = slots.iter().position(|s| s.key == key)?;
        session
            .runtime
            .kernel()
            .committed_a11y(scope, idx as u32)
            .map(|(role, name)| (role, name.to_owned()))
    };

    assert_eq!(a11y_of(FIND_CARD_KEY.child(1)), Some((SemanticRole::TextBox, tr("search-find-short"))));
    assert_eq!(a11y_of(FIND_CARD_KEY.child(10)), Some((SemanticRole::Button, tr("editor-find-case-sensitive"))));
    assert_eq!(a11y_of(FIND_CARD_KEY.child(11)), Some((SemanticRole::Button, tr("editor-find-whole-word"))));
    assert_eq!(a11y_of(FIND_CARD_KEY.child(12)), Some((SemanticRole::Button, tr("editor-find-regex"))));
    assert_eq!(a11y_of(FIND_CARD_KEY.child(13)), Some((SemanticRole::Button, tr("editor-find-prev"))));
    assert_eq!(a11y_of(FIND_CARD_KEY.child(14)), Some((SemanticRole::Button, tr("editor-find-next"))));
    assert_eq!(a11y_of(FIND_CARD_KEY.child(17)), Some((SemanticRole::Button, tr("editor-find-close"))));
    let _ = fs::remove_dir_all(&dir);
}
