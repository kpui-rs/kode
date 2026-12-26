// @author kongweiguang
#![deny(unsafe_code)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config_audit::{GitRepoSafety, audit_repo_config};
use crate::git::isolation::{GitCommandIsolation, GitConfigBlockReason, GitOpKind};
use crate::git::{GitCliRepo, GitError};
use crate::multi_repo::ResolvedGitDirs;

static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(0);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Self {
        let sequence = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kode-git-isolation-{label}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temporary test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn dirs(root: &Path) -> ResolvedGitDirs {
    let git_dir = root.join(".git");
    ResolvedGitDirs {
        worktree_root: root.to_path_buf(),
        git_dir: git_dir.clone(),
        common_dir: git_dir,
        is_linked_worktree: false,
    }
}

fn init_repo(root: &Path) {
    fs::create_dir_all(root).expect("create repository directory");
    let output = Command::new("git")
        .current_dir(root)
        .args(["init", "--quiet"])
        .output()
        .expect("start Git for test repository");
    assert!(
        output.status.success(),
        "git init failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn audits_worktree_config_and_recursive_includes() {
    let scratch = ScratchDir::new("worktree-config");
    let git_dir = scratch.path().join(".git");
    fs::create_dir_all(&git_dir).expect("create git dir");
    fs::write(
        git_dir.join("config"),
        "[extensions]\nworktreeConfig = true\n[include]\npath = shared.inc\n",
    )
    .expect("write common config");
    fs::write(git_dir.join("shared.inc"), "[include]\npath = nested.inc\n")
        .expect("write first include");
    fs::write(
        git_dir.join("nested.inc"),
        "[filter \"unsafe\"]\nclean = run-filter\n",
    )
    .expect("write nested include");
    fs::write(
        git_dir.join("config.worktree"),
        "[credential]\nhelper = custom\n",
    )
    .expect("write worktree config");

    let GitRepoSafety::Restricted(audit) = audit_repo_config(&dirs(scratch.path())) else {
        panic!("expected restricted worktree and included config");
    };
    assert!(audit.blocks_worktree_mutations());
    assert!(audit.blocks_remote_operations());
    assert_eq!(audit.findings().len(), 2);
}

#[test]
fn audits_existing_worktree_config_without_extension_flag() {
    let scratch = ScratchDir::new("worktree-existing");
    let git_dir = scratch.path().join(".git");
    fs::create_dir_all(&git_dir).expect("create git dir");
    fs::write(
        git_dir.join("config"),
        "[core]\nrepositoryformatversion = 0\n",
    )
    .expect("write common config");
    fs::write(
        git_dir.join("config.worktree"),
        "[core]\nsshCommand = custom-ssh\n",
    )
    .expect("write worktree config");

    let GitRepoSafety::Restricted(audit) = audit_repo_config(&dirs(scratch.path())) else {
        panic!("expected worktree-only restriction");
    };
    assert!(audit.blocks_remote_operations());
}

#[test]
fn include_cycles_missing_files_and_invalid_utf8_fail_closed() {
    let scratch = ScratchDir::new("unreadable");
    let git_dir = scratch.path().join(".git");
    fs::create_dir_all(&git_dir).expect("create git dir");
    fs::write(git_dir.join("config"), "[include]\npath = absent.inc\n")
        .expect("write missing include config");
    assert_eq!(
        audit_repo_config(&dirs(scratch.path())),
        GitRepoSafety::Unreadable
    );

    fs::write(git_dir.join("config"), "[include]\npath = a.inc\n").expect("reset config");
    fs::write(git_dir.join("a.inc"), "[include]\npath = b.inc\n").expect("write a");
    fs::write(git_dir.join("b.inc"), "[include]\npath = a.inc\n").expect("write b");
    assert_eq!(
        audit_repo_config(&dirs(scratch.path())),
        GitRepoSafety::Unreadable
    );

    fs::write(
        git_dir.join("config"),
        "[extensions]\nworktreeConfig = true\n",
    )
    .expect("enable missing worktree config");
    assert_eq!(
        audit_repo_config(&dirs(scratch.path())),
        GitRepoSafety::Unreadable
    );

    fs::write(git_dir.join("config"), "[include]\npath = depth-1.inc\n")
        .expect("write depth config");
    for depth in 1..=5 {
        let contents = if depth == 5 {
            "[core]\nrepositoryformatversion = 0\n".to_owned()
        } else {
            format!("[include]\npath = depth-{}.inc\n", depth + 1)
        };
        fs::write(git_dir.join(format!("depth-{depth}.inc")), contents)
            .expect("write depth include");
    }
    assert_eq!(
        audit_repo_config(&dirs(scratch.path())),
        GitRepoSafety::Unreadable
    );

    fs::write(git_dir.join("config"), [0xff, 0xfe]).expect("write invalid UTF-8");
    assert_eq!(
        audit_repo_config(&dirs(scratch.path())),
        GitRepoSafety::Unreadable
    );
}

#[test]
fn conditional_include_modes_are_evaluated_and_unknown_modes_fail_closed() {
    let scratch = ScratchDir::new("conditional-include");
    let git_dir = scratch.path().join(".git");
    fs::create_dir_all(&git_dir).expect("create git dir");
    fs::write(
        git_dir.join("danger.inc"),
        "[credential]\nhelper = custom\n",
    )
    .expect("write conditional include");
    let condition = git_dir.to_string_lossy().replace('\\', "/");
    fs::write(
        git_dir.join("config"),
        format!("[includeIf \"gitdir/i:{condition}/\"]\npath = danger.inc\n"),
    )
    .expect("write matching condition");
    assert!(matches!(
        audit_repo_config(&dirs(scratch.path())),
        GitRepoSafety::Restricted(ref audit) if audit.blocks_remote_operations()
    ));

    fs::write(
        git_dir.join("config"),
        "[includeIf \"onbranch:main\"]\npath = danger.inc\n",
    )
    .expect("write unsupported condition");
    assert_eq!(
        audit_repo_config(&dirs(scratch.path())),
        GitRepoSafety::Unreadable
    );
}

#[test]
fn blocked_remote_and_worktree_operations_return_structured_errors() {
    let scratch = ScratchDir::new("operation-gates");
    let root = scratch.path().join("repo");
    init_repo(&root);
    let config = root.join(".git/config");
    fs::OpenOptions::new()
        .append(true)
        .open(&config)
        .expect("open config")
        .write_all(b"\n[core]\nsshCommand = custom-ssh\n")
        .expect("append ssh command");
    let repo = GitCliRepo::open(&root).expect("open repository");
    let remote_error =
        GitCommandIsolation::build_command(GitOpKind::Remote, &repo, false, ["fetch", "origin"])
            .expect_err("remote operation should be blocked");
    assert!(matches!(
        remote_error,
        GitError::RepositoryConfigBlocked {
            op_kind: GitOpKind::Remote,
            reason: GitConfigBlockReason::RepositoryRemoteConfiguration,
            ..
        }
    ));

    fs::write(
        &config,
        "[core]\nrepositoryformatversion = 0\n\n[filter \"unsafe\"]\nsmudge = run-filter\n",
    )
    .expect("write filter config");
    let filter_error = GitCommandIsolation::build_command(
        GitOpKind::WorktreeMutating,
        &repo,
        false,
        ["checkout", "HEAD"],
    )
    .expect_err("worktree operation should be blocked");
    assert!(matches!(
        filter_error,
        GitError::RepositoryConfigBlocked {
            op_kind: GitOpKind::WorktreeMutating,
            reason: GitConfigBlockReason::RepositoryFilterConfiguration,
            ..
        }
    ));
}

#[test]
fn unreadable_config_blocks_remote_and_worktree_mutations() {
    let scratch = ScratchDir::new("unreadable-gates");
    let root = scratch.path().join("repo");
    init_repo(&root);
    fs::write(root.join(".git/config"), "[include]\npath = missing.inc\n")
        .expect("write unreadable include");
    let repo = GitCliRepo::open(&root).expect("open repository");
    for (kind, args) in [
        (GitOpKind::Remote, vec!["fetch", "origin"]),
        (GitOpKind::WorktreeMutating, vec!["checkout", "HEAD"]),
    ] {
        let error = GitCommandIsolation::build_command(kind, &repo, false, args)
            .expect_err("unreadable config must block the operation");
        assert!(matches!(
            error,
            GitError::RepositoryConfigBlocked {
                reason: GitConfigBlockReason::UnreadableAudit,
                ..
            }
        ));
    }
}

#[test]
fn clean_repository_builder_keeps_user_auth_configuration_available() {
    let scratch = ScratchDir::new("clean-auth");
    let root = scratch.path().join("repo");
    init_repo(&root);
    let repo = GitCliRepo::open(&root).expect("open repository");
    let command =
        GitCommandIsolation::build_command(GitOpKind::Remote, &repo, false, ["fetch", "origin"])
            .expect("clean repository remote command should build");
    let args = command
        .get_args()
        .filter_map(|arg| arg.to_str())
        .collect::<Vec<_>>();
    assert!(!args.iter().any(|arg| arg.starts_with("credential.helper=")));
    assert!(!command.get_envs().any(|(key, value)| {
        key == "HOME" || key == "USERPROFILE" || (key == "GIT_CONFIG_GLOBAL" && value.is_some())
    }));
}

#[cfg(windows)]
#[test]
fn default_isolation_never_executes_a_real_pre_commit_hook() {
    let scratch = ScratchDir::new("hook-integration");
    let root = scratch.path().join("repo");
    init_repo(&root);
    let hooks = root.join(".git/hooks");
    fs::create_dir_all(&hooks).expect("create hooks directory");
    let marker = root.join("hook-executed");
    fs::write(
        hooks.join("pre-commit"),
        "#!/bin/sh\necho executed > hook-executed\nexit 1\n",
    )
    .expect("write real pre-commit script");
    fs::write(root.join("file.txt"), "content\n").expect("write staged file");
    let add = Command::new("git")
        .current_dir(&root)
        .args(["add", "--", "file.txt"])
        .output()
        .expect("stage file for hook test");
    assert!(add.status.success(), "git add failed");

    let repo = GitCliRepo::open(&root).expect("open repository");
    let commit = GitCommandIsolation::build_command(
        GitOpKind::LocalWrite,
        &repo,
        false,
        [
            "-c",
            "user.name=Kode Test",
            "-c",
            "user.email=kode-test@example.invalid",
            "commit",
            "-m",
            "hook isolation",
        ],
    )
    .expect("build isolated commit")
    .output()
    .expect("run isolated commit");
    assert!(
        commit.status.success(),
        "commit failed: {}",
        String::from_utf8_lossy(&commit.stderr)
    );
    assert!(!marker.exists(), "repository pre-commit hook executed");
}
