// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "Shared test harness helpers consumed selectively across unit test modules."
)]

//! Shared unit-test fixtures for workspace/git temp dirs, workbench sessions, input events,
//! and multi-theme WCAG contrast checks.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kpui::kit::contrast_ratio;
use kpui::platform::PlatformEvent;
use kpui::prelude::{Color, HeadlessHost, Px, ScaleFactor, Size, WindowId};

use crate::fixture::{WorkbenchSession, create_workbench_runtime_with_settings};
use crate::theme::KodeThemeId;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::shell_state::SettingsState;
use crate::workbench_app::theme::UiTheme;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// RAII temporary workspace directory with automatic cleanup of the root and any extra paths.
pub(crate) struct TempWorkspace {
    root: PathBuf,
    extras: Vec<PathBuf>,
}

impl TempWorkspace {
    /// Creates an isolated directory under `std::env::temp_dir()`.
    pub(crate) fn new(tag: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode-test-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir {}: {e}", root.display()));
        Self {
            root,
            extras: Vec::new(),
        }
    }

    /// Returns the workspace root path.
    pub(crate) fn path(&self) -> &Path {
        &self.root
    }

    /// Creates a nested directory relative to the workspace root.
    pub(crate) fn mkdir(&self, rel: &str) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(&p).unwrap_or_else(|e| panic!("mkdir {}: {e}", p.display()));
        p
    }

    /// Writes a UTF-8 file relative to the workspace root, creating parent directories as needed.
    pub(crate) fn write(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir parent: {e}"));
        }
        fs::write(&p, content).unwrap_or_else(|e| panic!("write {}: {e}", p.display()));
        p
    }

    /// Registers an additional path (such as a linked worktree) to be removed on drop.
    pub(crate) fn add_extra_cleanup(&mut self, path: PathBuf) {
        self.extras.push(path);
    }

    /// Opens a `KodeWorkbench` rooted at this temporary workspace.
    pub(crate) fn open_workbench(&self) -> KodeWorkbench {
        KodeWorkbench::new(&self.root).unwrap_or_else(|e| panic!("workbench init failed: {e}"))
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        for path in self.extras.drain(..) {
            let _ = fs::remove_dir_all(path);
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Runs `git -C <dir> <args...>` and returns stdout, panicking on non-zero exit.
pub(crate) fn run_git(dir: &Path, args: &[&str]) -> String {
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

/// Initializes a git repository at `dir` with an initial `base.txt` commit on branch `main`.
pub(crate) fn init_git_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap_or_else(|e| panic!("mkdir repo {}: {e}", dir.display()));
    run_git(dir, &["init", "-b", "main"]);
    run_git(dir, &["config", "user.name", "kongweiguang"]);
    run_git(dir, &["config", "user.email", "240524885@qq.com"]);
    fs::write(dir.join("base.txt"), "base\n").unwrap_or_else(|e| panic!("write base.txt: {e}"));
    run_git(dir, &["add", "-A"]);
    run_git(dir, &["commit", "-m", "init"]);
}

/// RAII temporary git repository backed by [`TempWorkspace`].
pub(crate) struct TempGitRepo {
    ws: TempWorkspace,
}

impl TempGitRepo {
    /// Creates and initializes a standalone git repository with an initial commit.
    pub(crate) fn new(tag: &str) -> Self {
        let ws = TempWorkspace::new(tag);
        init_git_repo(ws.path());
        Self { ws }
    }

    /// Returns the repository root path.
    pub(crate) fn path(&self) -> &Path {
        self.ws.path()
    }

    /// Runs a git command inside this repository and returns stdout.
    pub(crate) fn git(&self, args: &[&str]) -> String {
        run_git(self.ws.path(), args)
    }

    /// Writes a file, stages it, and commits it with `msg`.
    pub(crate) fn write_and_commit(&self, rel: &str, content: &str, msg: &str) {
        self.ws.write(rel, content);
        self.git(&["add", "-A"]);
        self.git(&["commit", "-m", msg]);
    }

    /// Creates a new branch at `HEAD` without switching to it.
    pub(crate) fn create_branch(&self, name: &str) {
        self.git(&["branch", name]);
    }
}

/// Minimal `RuntimeHost` that replays queued platform events in headless tests.
#[derive(Debug)]
pub(crate) struct EventQueueHost {
    pub(crate) viewport: Size<Px>,
    pub(crate) events: VecDeque<PlatformEvent>,
}

impl EventQueueHost {
    /// Creates a host with the given viewport and pre-queued events.
    pub(crate) fn new(viewport: Size<Px>, events: VecDeque<PlatformEvent>) -> Self {
        Self { viewport, events }
    }
}

impl kpui::host::RuntimeHost for EventQueueHost {
    fn window_id(&self) -> Option<WindowId> {
        Some(WindowId::INVALID)
    }

    fn viewport(&self) -> Size<Px> {
        self.viewport
    }

    fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor::STANDARD_1X
    }

    fn next_event(&mut self) -> Result<Option<PlatformEvent>, kpui::host::HostError> {
        Ok(self.events.pop_front())
    }

    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities {
            platform_events: true,
            text_shaping: false,
            frame_presentation: false,
        }
    }
}

impl crate::fixture::host::HitTestHostExt for EventQueueHost {}

/// Builds a pressed `KeyInput` platform event for `WindowId::INVALID`.
pub(crate) fn key_down(virtual_key: u32, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key,
        pressed: true,
        modifiers,
    }
}

/// Builds a `TextInput` platform event for `WindowId::INVALID`.
pub(crate) fn text_input(text: &str) -> PlatformEvent {
    PlatformEvent::TextInput {
        window: WindowId::INVALID,
        text: text.to_owned(),
        from_ime: false,
    }
}

/// Opens a `WorkbenchState` backed by `KodeWorkbench::new(root)`.
pub(crate) fn make_state(root: &Path) -> WorkbenchState {
    let wb = KodeWorkbench::new(root).unwrap_or_else(|e| panic!("open wb: {e}"));
    let controller = std::rc::Rc::new(std::cell::RefCell::new(wb));
    WorkbenchState::new(controller, WindowId::INVALID)
}

/// Opens a headless `WorkbenchSession` at `1280x820` using a fresh `settings.jsonc`.
pub(crate) fn open_session(root: &Path, theme: UiTheme) -> WorkbenchSession<HeadlessHost> {
    open_headless_session(root, Size::new(Px(1280.0), Px(820.0)), theme)
}

/// Opens a headless `WorkbenchSession` with an explicit viewport size and theme.
pub(crate) fn open_headless_session(
    root: &Path,
    viewport: Size<Px>,
    theme: UiTheme,
) -> WorkbenchSession<HeadlessHost> {
    let settings_path = root.join("settings.jsonc");
    if !settings_path.exists() {
        fs::write(&settings_path, "{}\n").unwrap_or_else(|e| panic!("write settings: {e}"));
    }
    let settings = SettingsState::load_from_startup_path(&settings_path);
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        settings,
        HeadlessHost::new(viewport),
        root,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .dispatch_message(WorkbenchMsg::SetTheme(theme))
        .unwrap_or_else(|e| panic!("set theme: {e}"));
    session
}

/// Alpha-composites `fg` at `alpha` over an opaque `bg` color.
pub(crate) fn blend_over(fg: Color, alpha: f32, bg: Color) -> Color {
    let [fr, fg_g, fb, _] = fg.to_rgba8_premul();
    let [br, bg_g, bb, _] = bg.to_rgba8_premul();
    let inv = 1.0 - alpha;
    Color::from_rgba8_unpremultiplied(
        (f32::from(fr) * alpha + f32::from(br) * inv)
            .round()
            .min(255.0) as u8,
        (f32::from(fg_g) * alpha + f32::from(bg_g) * inv)
            .round()
            .min(255.0) as u8,
        (f32::from(fb) * alpha + f32::from(bb) * inv)
            .round()
            .min(255.0) as u8,
        255,
    )
}

/// Verifies WCAG contrast ratios for every theme in `KodeThemeId::ALL`.
pub(crate) fn assert_contrast_matrix<F>(label: &str, min_ratio: f32, mut pair_fn: F)
where
    F: FnMut(KodeThemeId) -> (Color, Color),
{
    for theme in KodeThemeId::ALL {
        let (fg, bg) = pair_fn(theme);
        let ratio = contrast_ratio(fg, bg);
        assert!(
            ratio >= min_ratio,
            "{label} contrast failed for {theme:?}: ratio {ratio:.2} < {min_ratio:.2}"
        );
    }
}
