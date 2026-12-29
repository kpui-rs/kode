// @author kongweiguang

//! Real-CLI temporary repository fixtures and focused branch workflow regressions.

mod branch_checks;
mod remote_checks;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(1);

/// Disposable worktree or bare remote backed by the real `git` CLI.
pub(super) struct TempGit {
    pub(super) root: PathBuf,
    extra: std::cell::RefCell<Vec<PathBuf>>,
}

impl TempGit {
    pub(super) fn new(label: &str, bare: bool) -> Self {
        let seq = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("kode-e7-git-{label}-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create {}: {error}", root.display()));
        let fixture = Self {
            root,
            extra: std::cell::RefCell::new(Vec::new()),
        };
        if bare {
            fixture.git(&["init", "--bare", "-q"]);
        } else {
            fixture.git(&["init", "-q", "-b", "main"]);
            fixture.git(&["config", "user.name", "Kode E7"]);
            fixture.git(&["config", "user.email", "e7@example.invalid"]);
        }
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

    pub(super) fn current_branch(&self) -> String {
        self.git(&["branch", "--show-current"])
    }

    pub(super) fn write_hook(&self, name: &str, body: &[u8]) {
        let hooks_dir = if self.root.join("hooks").is_dir() {
            self.root.join("hooks")
        } else {
            self.root.join(".git").join("hooks")
        };
        let hook = hooks_dir.join(name);
        if let Some(parent) = hook.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&hook, body).unwrap_or_else(|error| panic!("write hook {name}: {error}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755));
        }
    }
}

impl Drop for TempGit {
    fn drop(&mut self) {
        for path in self.extra.borrow().iter() {
            let _ = std::fs::remove_dir_all(path);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Creates a worktree plus a linked worktree occupying `branch`.
pub(super) fn add_busy_worktree(repo: &TempGit, branch: &str) {
    let seq = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("kode-e7-wt-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    repo.git(&[
        "worktree",
        "add",
        "-b",
        branch,
        path.to_string_lossy().as_ref(),
        "HEAD",
    ]);
    repo.extra.borrow_mut().push(path);
}

/// Initializes a repo with one baseline commit on `main`.
pub(super) fn seeded_repo(label: &str) -> TempGit {
    let repo = TempGit::new(label, false);
    repo.write("a.txt", "base-a\n");
    repo.write("b.txt", "base-b\n");
    repo.commit_all("baseline");
    repo
}

/// Opens a real `GitCliRepo` at `root`.
pub(super) fn open_repo(root: &Path) -> crate::GitCliRepo {
    crate::GitCliRepo::open(root)
        .unwrap_or_else(|error| panic!("open repo {}: {error}", root.display()))
}
