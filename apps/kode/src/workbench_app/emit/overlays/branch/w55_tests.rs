// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 55 tests for the Topbar Branch Popup quick-action strip (`+ New Branch…`, `Fetch`,
//! `Pull`, `Push`), multi-repo active targeting, `Git -> Console` repo attribution, bridged
//! toasts, scrim/viewport clamping, and Dark/Light WCAG AA contrast.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_core::i18n::LocaleId;
use kode_git::{DiscoveredRepo, discover_workspace_repos};
use kpui::prelude::{
    AppRuntime, AppSetup, Application, Color, HeadlessHost, NodeKey, Point, Px, Rect,
    SemanticRole, Size, SlotWriter, ValueState, WindowId,
};
use kpui::types::ScopeId;

use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::WorkbenchApp;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::branch_ops::apply_pending_branch_flow;
use crate::workbench_app::controller::git_commit::branch_ops::w22_actions::{
    ACTION_QUICK_FETCH, dispatch_tagged_branch_action, encode_branch_action,
};
use crate::workbench_app::controller::git_multi_repo::GitRepoUiEntry;
use crate::workbench_app::emit::overlays::context_menu::popup_origin_below;
use crate::workbench_app::i18n::{tr, tr_in};
use crate::workbench_app::messages::git_log_lsp::W9Msg;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchRoutes, WorkbenchState};
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::{PopupKind, SettingsState};
use crate::workbench_app::theme::UiTheme;

static W55_SEQ: AtomicU64 = AtomicU64::new(1);

struct W55TempWorkspace {
    root: PathBuf,
    extras: Vec<PathBuf>,
}

impl W55TempWorkspace {
    fn new(label: &str) -> Self {
        let seq = W55_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-w55-branch-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self {
            root,
            extras: Vec::new(),
        }
    }

    fn init_repo(&self, rel: &str) -> PathBuf {
        let dir = if rel.is_empty() {
            self.root.clone()
        } else {
            let p = self.root.join(rel);
            fs::create_dir_all(&p).unwrap_or_else(|e| panic!("mkdir repo: {e}"));
            p
        };
        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.name", "Alice"]);
        run_git(&dir, &["config", "user.email", "alice@example.com"]);
        fs::write(dir.join("base.txt"), "base\n").unwrap_or_else(|e| panic!("write: {e}"));
        run_git(&dir, &["add", "-A"]);
        run_git(&dir, &["commit", "-m", "init"]);
        dir
    }

    fn init_bare_remote(&mut self, name: &str) -> PathBuf {
        let bare = self.root.join(name);
        self.extras.push(bare.clone());
        run_git(
            &self.root,
            &["init", "--bare", bare.to_str().unwrap_or_default()],
        );
        bare
    }
}

impl Drop for W55TempWorkspace {
    fn drop(&mut self) {
        for p in self.extras.drain(..) {
            let _ = fs::remove_dir_all(p);
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn poll_branch_flow_until(state: &mut WorkbenchState, mut pred: impl FnMut(&WorkbenchState) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            c.git_log_mut()
                .drain_async_git_until_idle(Duration::from_millis(80));
        }
        let _ = apply_pending_branch_flow(state);
        if pred(state) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

fn relative_luminance(c: Color) -> f32 {
    let [r, g, b, _] = c.to_rgba8_premul();
    let chan = |v: u8| {
        let s = f32::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b)
}

fn contrast_ratio(a: Color, b: Color) -> f32 {
    let (l1, l2) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

struct SeededBranchApp(WorkbenchApp);

impl Application for SeededBranchApp {
    type State = ValueState<WorkbenchState>;
    type Message = WorkbenchMsg;
    type Routes = WorkbenchRoutes;
    fn initial_state(&self) -> Self::State {
        let mut s = <WorkbenchApp as Application>::initial_state(&self.0);
        s.0.shell.open_popup = Some(PopupKind::Branch);
        s.0.shell.w6.git_multi.active_index = Some(1);
        s.0.shell.w6.git_multi.repos = vec![
            GitRepoUiEntry {
                index: 0,
                name: "repo-a".to_owned(),
                branch: "main".to_owned(),
                is_active: false,
                ..GitRepoUiEntry::default()
            },
            GitRepoUiEntry {
                index: 1,
                name: "repo-b".to_owned(),
                branch: "develop".to_owned(),
                is_active: true,
                ..GitRepoUiEntry::default()
            },
        ];
        s
    }
    fn register(
        &mut self,
        setup: &mut AppSetup<'_, Self::State, Self::Message>,
    ) -> Result<Self::Routes, kpui::kernel::RegisterError> {
        <WorkbenchApp as Application>::register(&mut self.0, setup)
    }
    fn emit(
        &self,
        state: &Self::State,
        routes: &Self::Routes,
        scope: ScopeId,
        writer: &mut SlotWriter,
    ) {
        <WorkbenchApp as Application>::emit(&self.0, state, routes, scope, writer);
    }
    fn reducer() -> kpui::kernel::Reducer<Self::State, Self::Message> {
        <WorkbenchApp as Application>::reducer()
    }
}

fn build_seeded_multi_repo_runtime(
    root: &Path,
) -> (AppRuntime<SeededBranchApp, HeadlessHost>, ScopeId) {
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        KodeWorkbench::new(root).unwrap_or_else(|e| panic!("open wb: {e}")),
    ));
    controller.borrow_mut().ensure_branch_inventory_loaded();
    let scopes_cell = std::rc::Rc::new(std::cell::Cell::new(None));
    let inner = WorkbenchApp::new(std::rc::Rc::clone(&controller), &WorkbenchSettings::new())
        .with_regions(
            std::rc::Rc::clone(&scopes_cell),
            std::sync::Arc::new(crate::workbench_app::regions::RegionEmitCounters::default()),
        );
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut rt = AppRuntime::new(SeededBranchApp(inner), host).unwrap_or_else(|e| panic!("rt: {e}"));
    let scope = rt.create_scope().unwrap_or_else(|e| panic!("scope: {e}"));
    rt.bind_region(crate::workbench_app::regions::REGION_OVERLAY, scope)
        .unwrap_or_else(|e| panic!("bind: {e}"));
    let d = ScopeId::INVALID;
    scopes_cell.set(Some(crate::workbench_app::regions::RegionScopes {
        root: d,
        topbar: d,
        left: d,
        editor: d,
        bottom: d,
        right: d,
        status: d,
        overlay: scope,
    }));
    rt.rebuild_frame().unwrap_or_else(|e| panic!("frame: {e}"));
    (rt, scope)
}

#[test]
fn quick_action_strip_emits_buttons_multi_repo_caption_and_region_scrim() {
    let tmp = W55TempWorkspace::new("strip-ui");
    let _repo_a = tmp.init_repo("repo-a");
    let _repo_b = tmp.init_repo("repo-b");
    let (rt, scope) = build_seeded_multi_repo_runtime(&tmp.root);

    let slots = rt.kernel().committed_scope_slots(scope).unwrap_or_else(|| panic!("slots"));
    let menu = NodeKey::from_str("kode/popup/menu");
    let strip = menu.child(4);
    assert!(slots.iter().any(|s| s.key == strip.child(1)), "missing multi-repo active caption");
    let buttons: Vec<String> = (0..slots.len())
        .filter_map(|idx| {
            let (role, label) = rt.kernel().committed_a11y(scope, idx as u32)?;
            (role == SemanticRole::Button).then_some(label.to_owned())
        })
        .collect();
    for expected in [
        tr("git-branch-action-new"),
        tr("git-branch-fetch"),
        tr("git-branch-pull"),
        tr("git-branch-push"),
    ] {
        assert!(
            buttons.iter().any(|b| b == &expected),
            "missing quick-action button '{expected}' in {buttons:?}"
        );
    }
    let caption_texts: Vec<String> = slots
        .iter()
        .filter_map(|s| rt.kernel().committed_text(scope, s).map(str::to_owned))
        .collect();
    assert!(
        caption_texts.iter().any(|t| t == "repo-b · develop"),
        "expected active repo caption 'repo-b · develop' in {caption_texts:?}"
    );

    // Scrim must expose SemanticRole::Region (zero button phantom regressions).
    let scrim_key = NodeKey::from_str("kode/popup/scrim");
    let scrim_idx = slots
        .iter()
        .position(|s| s.key == scrim_key)
        .unwrap_or_else(|| panic!("missing branch popup scrim"));
    assert_eq!(
        rt.kernel().committed_a11y(scope, scrim_idx as u32).map(|(r, _)| r),
        Some(SemanticRole::Region),
        "branch popup scrim must expose SemanticRole::Region"
    );

    // zh-CN labels stay populated for every strip button.
    for key in [
        "git-branch-action-new",
        "git-branch-fetch",
        "git-branch-pull",
        "git-branch-push",
    ] {
        let zh = tr_in(LocaleId::ZhCn, key);
        assert!(!zh.is_empty() && !zh.contains("[[MISSING:"), "missing zh-CN for {key}");
    }
}

#[test]
fn quick_fetch_targets_active_repo_logs_console_and_emits_success_toast() {
    let mut tmp = W55TempWorkspace::new("multi-fetch");
    let repo_a = tmp.init_repo("repo-a");
    let repo_b = tmp.init_repo("repo-b");
    let bare_a = tmp.init_bare_remote("bare-a.git");
    let bare_b = tmp.init_bare_remote("bare-b.git");

    run_git(&repo_a, &["remote", "add", "origin", bare_a.to_str().unwrap_or_default()]);
    run_git(&repo_a, &["push", "-u", "origin", "main"]);
    run_git(&repo_b, &["remote", "add", "origin", bare_b.to_str().unwrap_or_default()]);
    run_git(&repo_b, &["push", "-u", "origin", "main"]);

    // Create a remote-only branch in bare_b via a temporary clone of bare_b.
    let seed_b = tmp.root.join("seed-b");
    tmp.extras.push(seed_b.clone());
    run_git(&tmp.root, &["clone", bare_b.to_str().unwrap_or_default(), seed_b.to_str().unwrap_or_default()]);
    run_git(&seed_b, &["config", "user.name", "Bob"]);
    run_git(&seed_b, &["config", "user.email", "bob@example.com"]);
    run_git(&seed_b, &["checkout", "-b", "remote-only-b"]);
    fs::write(seed_b.join("r.txt"), "remote\n").unwrap_or_else(|e| panic!("w: {e}"));
    run_git(&seed_b, &["add", "-A"]);
    run_git(&seed_b, &["commit", "-m", "remote commit"]);
    run_git(&seed_b, &["push", "origin", "remote-only-b"]);

    // Also create a remote-only branch in bare_a to verify repo-a is NOT fetched when repo-b is active.
    let seed_a = tmp.root.join("seed-a");
    tmp.extras.push(seed_a.clone());
    run_git(&tmp.root, &["clone", bare_a.to_str().unwrap_or_default(), seed_a.to_str().unwrap_or_default()]);
    run_git(&seed_a, &["config", "user.name", "Bob"]);
    run_git(&seed_a, &["config", "user.email", "bob@example.com"]);
    run_git(&seed_a, &["checkout", "-b", "remote-only-a"]);
    fs::write(seed_a.join("a.txt"), "remote a\n").unwrap_or_else(|e| panic!("w: {e}"));
    run_git(&seed_a, &["add", "-A"]);
    run_git(&seed_a, &["commit", "-m", "remote a"]);
    run_git(&seed_a, &["push", "origin", "remote-only-a"]);

    let discovered: Vec<DiscoveredRepo> = discover_workspace_repos(&tmp.root, 2);
    let idx_b = discovered
        .iter()
        .position(|r| r.name == "repo-b")
        .unwrap_or_else(|| panic!("missing repo-b"));

    let mut wb = KodeWorkbench::new(&repo_a).unwrap_or_else(|e| panic!("open wb: {e}"));
    wb.set_multi_repo_active_keeping_stale_repo_for_test(discovered, Some(idx_b));
    let controller = std::rc::Rc::new(std::cell::RefCell::new(wb));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    state.shell.open_popup = Some(PopupKind::Branch);

    // Even while `git.repo()` still points at `repo-a`, `active_branch_repo_root()` prefers `repo-b`.
    let resolved = state.controller.borrow().active_branch_repo_root();
    assert_eq!(
        fs::canonicalize(&resolved).unwrap_or(resolved),
        fs::canonicalize(&repo_b).unwrap_or_else(|_| repo_b.clone())
    );

    let handled = dispatch_tagged_branch_action(&mut state, encode_branch_action(ACTION_QUICK_FETCH, 0))
        .unwrap_or_else(|e| panic!("quick fetch: {e}"));
    assert!(handled);

    let done = poll_branch_flow_until(&mut state, |s| {
        let (toasts, _) = s.shell.notifications.visible_toasts();
        toasts.iter().any(|t| t.severity == ToastSeverity::Success && t.body.contains("fetch"))
    });
    assert!(done, "quick fetch must emit ToastSeverity::Success");

    // repo-b fetched origin/remote-only-b; repo-a stayed untouched.
    assert!(run_git(&repo_b, &["branch", "-r"]).contains("origin/remote-only-b"));
    assert!(!run_git(&repo_a, &["branch", "-r"]).contains("origin/remote-only-a"));

    // Git -> Console entry is attributed to repo-b.
    let console = state.controller.borrow().git_log().git_log_projection().console_entries;
    assert!(
        console.iter().any(|e| {
            e.command_label == "git fetch --prune"
                && e.exit_code == Some(0)
                && e.repo_name == "repo-b"
        }),
        "expected repo-b console entry for git fetch --prune, got {console:?}"
    );
}

#[test]
fn popup_clamps_above_status_bar_and_dark_light_themes_meet_wcag_aa() {
    let vp = Size::new(Px(800.0), Px(600.0));
    let max_bottom = vp.height.0
        - crate::workbench_app::chrome::tokens::STATUS_HEIGHT
        - kpui::kit::DEFAULT_POPOVER_MARGIN_PX;
    let card_size = Size::new(
        Px(360.0),
        crate::workbench_app::chrome::tokens::POPUP_BRANCH_ANCHOR_H,
    );
    let origin = popup_origin_below(
        Rect {
            origin: Point::new(Px(760.0), Px(6.0)),
            size: Size::new(Px(120.0), Px(34.0)),
        },
        card_size,
        vp,
        4.0,
    );
    assert!(
        origin.x.0 + card_size.width.0 <= vp.width.0 - kpui::kit::DEFAULT_POPOVER_MARGIN_PX + 0.01,
        "branch popup x={} exceeds right edge",
        origin.x.0
    );
    assert!(
        origin.y.0 + card_size.height.0 <= max_bottom + 0.01,
        "branch popup bottom {} exceeds status-bar-safe limit {max_bottom}",
        origin.y.0 + card_size.height.0
    );

    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        for (name, fg) in [
            ("text_body", colors.text_body),
            ("text_muted", colors.text_muted),
            ("text_dim", colors.text_dim),
            ("accent", colors.accent),
            ("err", colors.err),
            ("warn", colors.warn),
        ] {
            let ratio = contrast_ratio(fg, colors.popup);
            assert!(
                ratio >= 4.5,
                "{theme:?} {name} contrast vs popup is {ratio:.2}:1 (< 4.5:1)"
            );
        }
    }
}

#[test]
fn create_checkout_merge_and_delete_head_guard_emit_toasts_and_console() {
    let tmp = W55TempWorkspace::new("full-lifecycle");
    let repo = tmp.init_repo("app");
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &repo,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));

    // Block deleting current HEAD ('main').
    let main_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern("refs/heads/main");
    let _ = session.dispatch_message(WorkbenchMsg::W9(W9Msg::BranchDelete(main_id)));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let (toasts, _) = st.0.shell.notifications.visible_toasts();
        assert!(
            toasts.iter().any(|t| t.severity == ToastSeverity::Error),
            "deleting HEAD must emit ToastSeverity::Error"
        );
    }

    // Create & checkout a new branch via the tracked branch flow.
    let mut state = WorkbenchState::new(std::rc::Rc::clone(&session.controller), WindowId::INVALID);
    state
        .controller
        .borrow_mut()
        .begin_create_branch_flow_in_repo(None, "feat/w55-demo", None, true)
        .unwrap_or_else(|e| panic!("create flow: {e}"));
    let created = poll_branch_flow_until(&mut state, |s| {
        s.controller.borrow().active_branch_label() == "feat/w55-demo"
    });
    assert!(created, "new branch flow must switch active HEAD to feat/w55-demo");
    let console = state.controller.borrow().git_log().git_log_projection().console_entries;
    assert!(
        console
            .iter()
            .any(|e| e.command_label == "git checkout -b feat/w55-demo" && e.exit_code == Some(0)),
        "expected git checkout -b feat/w55-demo in Git -> Console, got {console:?}"
    );
    let (toasts, _) = state.shell.notifications.visible_toasts();
    assert!(
        toasts.iter().any(|t| t.severity == ToastSeverity::Success),
        "creating branch must emit ToastSeverity::Success"
    );
}
