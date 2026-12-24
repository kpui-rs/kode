// @author kongweiguang
#![deny(unsafe_code)]

//! Full real-Git acceptance fixture verifying blobs, file modes, index stages, and commit trees.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_REPO: AtomicU64 = AtomicU64::new(1);

/// Temporary real Git repository and optional bare remote cleaned up automatically on drop.
struct GitFixture {
    root: PathBuf,
    remote: PathBuf,
}

impl GitFixture {
    fn new(label: &str) -> Self {
        let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("kode-git-p1-{label}-{}-{id}", std::process::id()));
        let root = base.join("work");
        let remote = base.join("remote.git");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir work failed: {e}"));
        fs::create_dir_all(&remote).unwrap_or_else(|e| panic!("mkdir remote failed: {e}"));

        let fixture = Self { root, remote };
        fixture.git_ok(&["init", "--initial-branch=main"]);
        fixture.git_ok(&["config", "user.name", "Kode Git Fixture"]);
        fixture.git_ok(&["config", "user.email", "git-fixture@example.invalid"]);
        fixture.git_ok(&["config", "core.autocrlf", "false"]);
        fixture
    }

    fn git(&self, args: &[&str]) -> Output {
        Command::new("git")
            .current_dir(&self.root)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?} failed to spawn: {e}"))
    }

    fn git_ok(&self, args: &[&str]) -> String {
        let output = self.git(args);
        assert!(
            output.status.success(),
            "git {args:?} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn write(&self, rel: &str, bytes: impl AsRef<[u8]>) {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        }
        fs::write(full, bytes).unwrap_or_else(|e| panic!("write {rel} failed: {e}"));
    }

    fn read_blob(&self, spec: &str) -> String {
        self.git_ok(&["show", spec])
    }

    fn index_stage_line(&self, rel: &str) -> String {
        self.git_ok(&["ls-files", "-s", "--", rel])
            .trim()
            .to_string()
    }

    fn tree_mode_for(&self, commit: &str, rel: &str) -> String {
        let out = self.git_ok(&["ls-tree", commit, "--", rel]);
        out.split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string()
    }

    fn setup_bare_remote(&self) {
        let init = Command::new("git")
            .current_dir(&self.remote)
            .args(["init", "--bare", "--initial-branch=main"])
            .output()
            .unwrap_or_else(|e| panic!("bare git init failed: {e}"));
        assert!(init.status.success(), "bare remote init failed");
        let url = self.remote.to_string_lossy().into_owned();
        self.git_ok(&["remote", "add", "origin", &url]);
    }
}

impl Drop for GitFixture {
    fn drop(&mut self) {
        if let Some(parent) = self.root.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }
}

/// Exercises partial stage, dirty edits, unrelated staged, untracked, delete/recreate,
/// CRLF, and `.gitattributes` while asserting real Git blobs, modes, and commit trees.
#[test]
fn git_fixture_partial_stage_dirty_unrelated_untracked_recreate_crlf_attributes() {
    let repo = GitFixture::new("core");
    repo.write(".gitattributes", "*.crlf text eol=crlf\n*.bin binary\n");
    repo.write("app.rs", "line1\nline2\nline3\nline4\n");
    repo.write("unrelated.txt", "before\n");
    repo.write("recreate.txt", "original\n");
    repo.write("win.crlf", "alpha\r\nbeta\r\n");
    repo.write("raw.bin", [0x00_u8, 0x01, 0x02, 0xff]);
    repo.git_ok(&["add", "--", "."]);
    repo.git_ok(&["commit", "-m", "baseline"]);
    let base_head = repo.git_ok(&["rev-parse", "HEAD"]).trim().to_string();

    // Verify commit tree file modes and binary blob fidelity.
    assert_eq!(repo.tree_mode_for(&base_head, "app.rs"), "100644");
    assert_eq!(repo.tree_mode_for(&base_head, ".gitattributes"), "100644");
    let raw_blob = repo.git(&["show", "HEAD:raw.bin"]).stdout;
    assert_eq!(raw_blob, vec![0x00_u8, 0x01, 0x02, 0xff]);

    // 1) Partial stage + dirty edit: stage line1 change via exact blob into index, keep line4 dirty.
    let staged_app = "line1-staged\nline2\nline3\nline4\n";
    let dirty_app = "line1-staged\nline2\nline3\nline4-dirty\n";
    repo.write("app.rs", staged_app);
    repo.git_ok(&["add", "--", "app.rs"]);
    repo.write("app.rs", dirty_app);
    assert_eq!(repo.read_blob(":app.rs"), staged_app);
    assert_eq!(
        fs::read_to_string(repo.root.join("app.rs")).unwrap_or_default(),
        dirty_app
    );

    // 2) Unrelated staged change must stay isolated in the index.
    repo.write("unrelated.txt", "staged-unrelated\n");
    repo.git_ok(&["add", "--", "unrelated.txt"]);

    // 3) Untracked file must stay outside index and commit tree.
    repo.write("untracked.tmp", "scratch\n");

    // 4) Delete then recreate file with new content.
    fs::remove_file(repo.root.join("recreate.txt")).unwrap_or_else(|e| panic!("{e}"));
    repo.write("recreate.txt", "recreated\n");
    repo.git_ok(&["add", "--", "recreate.txt"]);

    // 5) CRLF file governed by `.gitattributes` keeps normalized LF in repo blob and CRLF in worktree.
    repo.write("win.crlf", "alpha\r\ngamma\r\n");
    repo.git_ok(&["add", "--", "win.crlf"]);

    // Commit staged state and verify exact commit tree blobs.
    repo.git_ok(&["commit", "-m", "partial-and-unrelated"]);
    assert_eq!(repo.read_blob("HEAD:app.rs"), staged_app);
    assert_eq!(repo.read_blob("HEAD:unrelated.txt"), "staged-unrelated\n");
    assert_eq!(repo.read_blob("HEAD:recreate.txt"), "recreated\n");
    assert_eq!(repo.read_blob("HEAD:win.crlf"), "alpha\ngamma\n");
    assert!(repo.git(&["show", "HEAD:untracked.tmp"]).status.code() != Some(0));
    assert_eq!(
        fs::read_to_string(repo.root.join("app.rs")).unwrap_or_default(),
        dirty_app
    );
    let status = repo.git_ok(&["status", "--porcelain"]);
    assert!(
        status.contains(" M app.rs"),
        "status missing dirty app.rs: {status}"
    );
    assert!(
        status.contains("?? untracked.tmp"),
        "status missing untracked file: {status}"
    );
    assert_eq!(repo.tree_mode_for("HEAD", "recreate.txt"), "100644");
    assert!(!repo.index_stage_line("app.rs").is_empty());
}

/// Exercises real merge conflict, `index.lock` blocking, pre-commit hook failure, and push failure.
#[test]
fn git_fixture_conflict_index_lock_hook_failure_and_push_failure() {
    let repo = GitFixture::new("faults");
    repo.setup_bare_remote();
    repo.write("shared.txt", "base\n");
    repo.git_ok(&["add", "--", "shared.txt"]);
    repo.git_ok(&["commit", "-m", "init"]);
    repo.git_ok(&["push", "-u", "origin", "main"]);
    let remote_head_before = remote_rev_parse(&repo.remote, "refs/heads/main");

    // 1) Real merge conflict producing stages 1, 2, and 3 in the index.
    repo.git_ok(&["checkout", "-b", "topic"]);
    repo.write("shared.txt", "topic-side\n");
    repo.git_ok(&["add", "--", "shared.txt"]);
    repo.git_ok(&["commit", "-m", "topic-change"]);
    repo.git_ok(&["checkout", "main"]);
    repo.write("shared.txt", "main-side\n");
    repo.git_ok(&["add", "--", "shared.txt"]);
    repo.git_ok(&["commit", "-m", "main-change"]);
    let merge = repo.git(&["merge", "topic"]);
    assert!(!merge.status.success(), "expected real merge conflict");
    let unmerged = repo.git_ok(&["ls-files", "-u", "--", "shared.txt"]);
    assert!(unmerged.contains("\tshared.txt") && unmerged.lines().count() == 3);
    assert_eq!(repo.read_blob(":1:shared.txt"), "base\n");
    assert_eq!(repo.read_blob(":2:shared.txt"), "main-side\n");
    assert_eq!(repo.read_blob(":3:shared.txt"), "topic-side\n");
    repo.git_ok(&["merge", "--abort"]);

    // 2) `index.lock` prevents index mutation without corrupting prior index entry.
    let index_before = repo.index_stage_line("shared.txt");
    let lock_path = repo.root.join(".git/index.lock");
    fs::write(&lock_path, b"locked").unwrap_or_else(|e| panic!("{e}"));
    repo.write("shared.txt", "blocked-by-lock\n");
    let locked_add = repo.git(&["add", "--", "shared.txt"]);
    assert!(
        !locked_add.status.success(),
        "index.lock must reject git add"
    );
    assert_eq!(repo.index_stage_line("shared.txt"), index_before);
    fs::remove_file(&lock_path).unwrap_or_else(|e| panic!("{e}"));

    // 3) Pre-commit hook failure leaves HEAD and committed blob unchanged.
    let head_before_hook = repo.git_ok(&["rev-parse", "HEAD"]).trim().to_string();
    let hooks_dir = repo.root.join(".git/hooks");
    fs::create_dir_all(&hooks_dir).unwrap_or_else(|e| panic!("{e}"));
    let hook_path = hooks_dir.join("pre-commit");
    fs::write(&hook_path, "#!/bin/sh\necho blocked-by-hook >&2\nexit 1\n")
        .unwrap_or_else(|e| panic!("{e}"));
    mark_executable(&hook_path);
    repo.git_ok(&["add", "--", "shared.txt"]);
    let hooked_commit = repo.git(&["commit", "-m", "should-fail-hook"]);
    assert!(
        !hooked_commit.status.success(),
        "pre-commit hook must reject commit"
    );
    assert_eq!(repo.git_ok(&["rev-parse", "HEAD"]).trim(), head_before_hook);
    assert_eq!(repo.read_blob("HEAD:shared.txt"), "main-side\n");
    fs::remove_file(&hook_path).unwrap_or_else(|e| panic!("{e}"));

    // 4) Non-fast-forward / rejected push failure leaves remote ref unchanged.
    let remote_hooks = repo.remote.join("hooks");
    fs::create_dir_all(&remote_hooks).unwrap_or_else(|e| panic!("{e}"));
    let pre_receive = remote_hooks.join("pre-receive");
    fs::write(&pre_receive, "#!/bin/sh\nexit 1\n").unwrap_or_else(|e| panic!("{e}"));
    mark_executable(&pre_receive);
    repo.git_ok(&["commit", "-m", "local-only-commit"]);
    let push = repo.git(&["push", "origin", "main"]);
    assert!(!push.status.success(), "pre-receive hook must reject push");
    assert_eq!(
        remote_rev_parse(&repo.remote, "refs/heads/main"),
        remote_head_before
    );
    assert_eq!(repo.read_blob("HEAD:shared.txt"), "blocked-by-lock\n");
}

fn remote_rev_parse(remote: &Path, reference: &str) -> String {
    let output = Command::new("git")
        .current_dir(remote)
        .args(["rev-parse", reference])
        .output()
        .unwrap_or_else(|e| panic!("remote rev-parse failed: {e}"));
    assert!(output.status.success(), "remote rev-parse non-zero");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[cfg(unix)]
fn mark_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .unwrap_or_else(|e| panic!("hook metadata failed: {e}"))
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap_or_else(|e| panic!("hook chmod failed: {e}"));
}

#[cfg(not(unix))]
fn mark_executable(_path: &Path) {}
