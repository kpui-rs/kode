// @author kongweiguang

//! Branch workflow end-to-end tests (real temporary repositories and bare remotes).

mod local;
mod remote;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kpui::prelude::WindowId;

use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::controller::git_commit::{
    apply_pending_commit, reduce_git_commit_message,
};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

static NEXT_APP_FIXTURE: AtomicU64 = AtomicU64::new(1);

/// Disposable repository workspace or bare remote backed by the real `git` CLI.
pub(super) struct TempApp {
    pub(super) root: PathBuf,
    extra: RefCell<Vec<PathBuf>>,
}

impl TempApp {
    pub(super) fn new(label: &str, bare: bool) -> Self {
        let seq = NEXT_APP_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("kode-e7-app-{label}-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create {}: {error}", root.display()));
        let fixture = Self {
            root,
            extra: RefCell::new(Vec::new()),
        };
        if bare {
            fixture.git(&["init", "--bare", "-q"]);
        } else {
            fixture.git(&["init", "-q", "-b", "main"]);
            fixture.git(&["config", "user.name", "Kode E7 App"]);
            fixture.git(&["config", "user.email", "e7-app@example.invalid"]);
        }
        fixture
    }

    pub(super) fn seeded(label: &str) -> Self {
        let fixture = Self::new(label, false);
        fixture.write("a.txt", "base-a\n");
        fixture.commit_all("baseline");
        fixture
    }

    pub(super) fn path_str(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    pub(super) fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("git {args:?} failed to start: {error}"));
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    pub(super) fn git_allows(&self, args: &[&str]) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .output()
            .is_ok_and(|output| output.status.success())
    }

    pub(super) fn write(&self, relative: &str, text: &str) {
        let target = self.root.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .unwrap_or_else(|error| panic!("mkdir {}: {error}", parent.display()));
        }
        std::fs::write(&target, text.as_bytes())
            .unwrap_or_else(|error| panic!("write {}: {error}", target.display()));
    }

    pub(super) fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.root.join(relative))
            .unwrap_or_else(|error| panic!("read {relative}: {error}"))
            .replace("\r\n", "\n")
    }

    pub(super) fn commit_all(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    pub(super) fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    pub(super) fn branch(&self) -> String {
        self.git(&["branch", "--show-current"])
    }

    pub(super) fn add_remote(&self, remote: &Self) {
        self.git(&["remote", "add", "origin", &remote.path_str()]);
    }

    pub(super) fn clone_tracking(&self, remote: &Self, branch: &str) {
        self.add_remote(remote);
        self.git(&["fetch", "-q", "origin"]);
        self.git(&[
            "checkout",
            "-q",
            "-b",
            branch,
            "--track",
            &format!("origin/{branch}"),
        ]);
    }

    pub(super) fn add_busy_worktree(&self, branch: &str) {
        let seq = NEXT_APP_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kode-e7-app-wt-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        self.git(&[
            "worktree",
            "add",
            "-b",
            branch,
            path.to_string_lossy().as_ref(),
            "HEAD",
        ]);
        self.extra.borrow_mut().push(path);
    }
}

impl Drop for TempApp {
    fn drop(&mut self) {
        for path in self.extra.borrow().iter() {
            let _ = std::fs::remove_dir_all(path);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Opens a real workbench controller + workbench shell state over `root`.
pub(super) fn open_state(root: &Path) -> (Rc<RefCell<KodeWorkbench>>, WorkbenchState) {
    let controller = Rc::new(RefCell::new(
        KodeWorkbench::new(root)
            .unwrap_or_else(|error| panic!("open workbench {}: {error}", root.display())),
    ));
    let state = WorkbenchState::new(Rc::clone(&controller), WindowId::INVALID);
    (controller, state)
}

/// Interns one path/target string into the workbench shell interner.
pub(super) fn intern(state: &WorkbenchState, value: &str) -> u64 {
    state
        .paths
        .try_borrow_mut()
        .map(|mut paths| paths.intern(value))
        .unwrap_or(0)
}

/// Dispatches one git-commit/branch message through the real reducer.
pub(super) fn dispatch(state: &mut WorkbenchState, message: WorkbenchMsg) {
    let label = format!("{message:?}");
    reduce_git_commit_message(state, message)
        .unwrap_or_else(|error| panic!("dispatch {label} failed: {error}"));
}

/// Pumps async Git services and branch completion hooks until all work settles.
pub(super) fn pump(controller: &Rc<RefCell<KodeWorkbench>>, state: &mut WorkbenchState) {
    // Allow headroom for parallel git subprocess contention on Windows CI/dev machines.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        {
            let mut c = controller
                .try_borrow_mut()
                .unwrap_or_else(|error| panic!("controller borrow failed: {error}"));
            let _ = c.poll_async_services();
        }
        let _ = apply_pending_commit(state);
        let busy =
            state.shell.branch_flow.active.is_some() || state.shell.branch_flow.list_refreshing;
        let (git_updating, log_loading, committing) = {
            let c = controller
                .try_borrow()
                .unwrap_or_else(|error| panic!("controller borrow failed: {error}"));
            (
                c.git.is_updating(),
                c.git_log().git_log_projection().loading,
                c.git.is_committing(),
            )
        };
        if !busy && !git_updating && !log_loading && !committing {
            break;
        }
        if Instant::now() >= deadline {
            panic!(
                "pump timeout busy={busy} git_updating={git_updating} log_loading={log_loading} committing={committing} notice={:?}",
                state.shell.notice
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Returns the current localized notice string, if any.
pub(super) fn notice(state: &WorkbenchState) -> String {
    state.shell.notice.clone().unwrap_or_default()
}
