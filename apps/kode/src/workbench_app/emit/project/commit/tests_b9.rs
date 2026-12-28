// @author kongweiguang

//! B9 regression: `Commit (N)` must read the staged-entry count, not the total changed rows (A8).

use std::path::{Path, PathBuf};
use std::process::Command;

use kode_git::{GitCliRepo, build_change_entries};

use super::staged_commit_count;

/// Minimal disposable Git repo for exercising the live tri-state commit entries.
struct TempRepo {
    dir: PathBuf,
}

impl TempRepo {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "kode-b9-commit-{name}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let repo = Self { dir };
        repo.git(&["init", "-b", "main"]);
        repo.git(&["config", "user.name", "Kode B9"]);
        repo.git(&["config", "user.email", "b9@kode.local"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn write(&self, rel: &str, content: &str) {
        std::fs::write(self.dir.join(rel), content).unwrap_or_else(|e| panic!("write failed: {e}"));
    }

    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn commit_button_reads_staged_entry_count_not_total_rows() {
    let repo = TempRepo::new("mixed");
    repo.write("staged.txt", "base\n");
    repo.write("unstaged.txt", "base\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "base"]);

    // One fully staged path, one unstaged path, one untracked path.
    repo.write("staged.txt", "staged change\n");
    repo.git(&["add", "staged.txt"]);
    repo.write("unstaged.txt", "unstaged change\n");
    repo.write("untracked.txt", "brand new\n");

    let cli = GitCliRepo::open(repo.path()).unwrap_or_else(|e| panic!("open repo failed: {e}"));
    let snapshot = cli
        .status()
        .unwrap_or_else(|e| panic!("status failed: {e}"));
    let entries = build_change_entries(snapshot.entries());

    assert_eq!(entries.len(), 3, "three changed paths in the worktree");
    assert_eq!(
        staged_commit_count(&entries),
        1,
        "only the fully staged path is counted toward Commit (N)"
    );
}

#[test]
fn staged_commit_count_excludes_untracked_and_preserves_partial_staging() {
    // A repo with a staged-and-worktree-modified path counts once (partially staged).
    let repo = TempRepo::new("partial");
    repo.write("both.txt", "base\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "base"]);
    repo.write("both.txt", "staged part\n");
    repo.git(&["add", "both.txt"]);
    repo.write("both.txt", "worktree part\n");

    let cli = GitCliRepo::open(repo.path()).unwrap_or_else(|e| panic!("open repo failed: {e}"));
    let snapshot = cli
        .status()
        .unwrap_or_else(|e| panic!("status failed: {e}"));
    let entries = build_change_entries(snapshot.entries());
    assert_eq!(staged_commit_count(&entries), 1);
}
