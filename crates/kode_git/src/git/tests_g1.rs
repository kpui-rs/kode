// @author kongweiguang

//! Wave 5 WP-G1 tests: multi-repo topology, porcelain v2 -z parsing, literal paths, and pipes.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use super::command::{OutputLimits, run_process_bounded};
use super::status::parse_porcelain_v2_z;
use super::tests_support::{TempRepository, absolute, commit_all, must};
use super::*;
use crate::DocumentRevision;

fn doc_rev() -> DocumentRevision {
    DocumentRevision::new(101)
}

#[test]
fn subdirectory_workspace_and_nested_repos_map_to_deepest_owner() {
    let outer = TempRepository::new();
    outer.write("outer.txt", b"outer\n");
    outer.write("workspace/sub/a.txt", b"a\n");
    commit_all(&outer);

    let workspace = outer.root.join("workspace");
    let nested_dir = workspace.join("vendor").join("inner");
    std::fs::create_dir_all(&nested_dir).unwrap();
    let init = Command::new("git")
        .current_dir(&nested_dir)
        .args(["init", "--quiet"])
        .output()
        .unwrap();
    assert!(init.status.success(), "init nested repo failed");
    std::fs::write(nested_dir.join("lib.rs"), b"pub fn inner() {}\n").unwrap();

    // Also attach a linked worktree nested inside the workspace.
    let nested_wt = workspace.join("worktrees").join("wt1");
    let wt_add = outer.git(&["worktree", "add", "--detach", &absolute(&nested_wt), "HEAD"]);
    assert!(
        wt_add.status.success(),
        "nested worktree add failed: {}",
        String::from_utf8_lossy(&wt_add.stderr)
    );
    assert!(nested_wt.join(".git").is_file());

    let registry = must(RepoRegistry::discover(&workspace));
    assert_eq!(registry.len(), 3);

    let outer_loc = registry
        .resolve_path(workspace.join("sub/a.txt"))
        .expect("workspace file should resolve to outer repo");
    assert_eq!(outer_loc.repo_rel_path(), "workspace/sub/a.txt");

    let inner_loc = registry
        .resolve_path(nested_dir.join("lib.rs"))
        .expect("nested file should resolve to inner repo");
    assert_ne!(inner_loc.repo_id(), outer_loc.repo_id());
    assert_eq!(inner_loc.repo_rel_path(), "lib.rs");

    let wt_loc = registry
        .resolve_path(nested_wt.join("outer.txt"))
        .expect("linked worktree file should resolve to worktree");
    assert_ne!(wt_loc.repo_id(), outer_loc.repo_id());
    assert_ne!(wt_loc.repo_id(), inner_loc.repo_id());
    assert_eq!(wt_loc.repo_rel_path(), "outer.txt");
    let wt_info = registry.info(wt_loc.repo_id()).expect("worktree info");
    assert!(wt_info.is_linked_worktree());
    assert_ne!(wt_info.git_dir(), wt_info.common_dir());
    assert_eq!(wt_info.common_dir(), outer_loc.common_dir());

    // On-demand discovery also resolves nested repos added after initial scan.
    let late_dir = workspace.join("late");
    std::fs::create_dir_all(&late_dir).unwrap();
    let late_init = Command::new("git")
        .current_dir(&late_dir)
        .args(["init", "--quiet"])
        .output()
        .unwrap();
    assert!(late_init.status.success());
    let mut dynamic_registry = must(RepoRegistry::discover(&workspace));
    let late_loc = must(dynamic_registry.locate_path(late_dir.join("missing.rs")))
        .expect("late nested repo should be discovered on demand");
    assert_eq!(late_loc.repo_rel_path(), "missing.rs");
    assert_ne!(late_loc.repo_id(), outer_loc.repo_id());
}

#[test]
fn unborn_and_detached_head_status_are_reported_accurately() {
    let temp = TempRepository::new();
    temp.write("first.txt", b"hello\n");
    let repo = must(GitCliRepo::open(&temp.root));
    assert!(!repo.is_linked_worktree());

    let unborn = must(repo.status());
    assert!(unborn.branch().is_unborn());
    assert!(unborn.branch().head_oid().is_none());
    assert!(matches!(
        unborn.branch().head(),
        Some(GitHeadState::Branch(_))
    ));
    assert_eq!(unborn.entries().len(), 1);
    assert!(matches!(
        &unborn.entries()[0],
        GitStatusEntry::Untracked(path) if path == b"first.txt"
    ));

    // Stage and unstage on unborn HEAD using literal git add / git rm --cached.
    must(repo.stage_paths(&["first.txt"]));
    assert!(temp.is_staged("first.txt"));
    must(repo.unstage_paths(&["first.txt"]));
    assert!(!temp.is_staged("first.txt"));
    assert_eq!(
        std::fs::read(temp.root.join("first.txt")).ok(),
        Some(b"hello\n".to_vec())
    );

    // Commit and detach HEAD.
    commit_all(&temp);
    temp.git_checked(&["checkout", "--quiet", "--detach", "HEAD"]);
    let detached = must(repo.status());
    assert!(!detached.branch().is_unborn());
    assert!(detached.branch().head_oid().is_some());
    assert_eq!(detached.branch().head(), Some(&GitHeadState::Detached));
}

#[test]
fn sha256_repository_supports_discovery_status_and_hunk_transactions() {
    let temp_dir = std::env::temp_dir().join(format!("kode-git-sha256-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    let init = Command::new("git")
        .current_dir(&temp_dir)
        .args(["init", "--quiet", "--object-format=sha256"])
        .output()
        .unwrap();
    if !init.status.success() {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return;
    }
    let run_git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&temp_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run_git(&["config", "user.name", "SHA256 Test"]);
    run_git(&["config", "user.email", "sha256@example.invalid"]);
    run_git(&["config", "core.autocrlf", "false"]);
    std::fs::write(temp_dir.join("file.txt"), b"line1\nline2\n").unwrap();
    run_git(&["add", "--", "file.txt"]);
    run_git(&["commit", "--quiet", "-m", "initial sha256"]);
    std::fs::write(temp_dir.join("file.txt"), b"line1\nline2-mod\n").unwrap();

    let repo = must(GitCliRepo::open(&temp_dir));
    assert_eq!(repo.object_format(), ObjectFormat::Sha256);
    let status = must(repo.status());
    assert_eq!(
        status.branch().head_oid().map(|oid| oid.as_str().len()),
        Some(64)
    );
    let diff = must(repo.diff_worktree("file.txt", "line1\nline2-mod\n", doc_rev()));
    let hunk = diff.snapshot().hunks()[0].header().id();
    let tx = must(diff.stage_hunk(hunk));
    let outcome = must(tx.execute(&repo, doc_rev));
    assert_eq!(
        outcome.staged_blob().map(|oid| oid.as_str().len()),
        Some(64)
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn literal_special_filenames_round_trip_without_glob_or_option_injection() {
    let temp = TempRepository::new();
    #[cfg(unix)]
    let names = [
        "dir/space name.txt",
        "dir/bracket[a].txt",
        "dir/quote'it.txt",
        "-leading-dash.txt",
        "comma,file.txt",
        "unicode/中文文件.txt",
        "dir/glob*char?.txt",
    ];
    #[cfg(not(unix))]
    let names = [
        "dir/space name.txt",
        "dir/bracket[a].txt",
        "dir/quote'it.txt",
        "-leading-dash.txt",
        "comma,file.txt",
        "unicode/中文文件.txt",
    ];

    for name in &names {
        temp.write(name, b"v1\nline2\n");
    }
    let repo = must(GitCliRepo::open(&temp.root));
    must(repo.stage_paths(&names));
    for name in &names {
        assert!(temp.is_staged(name), "expected {name} to be staged");
    }
    commit_all(&temp);

    for name in &names {
        let updated = format!("v2-{name}\nline2\n");
        temp.write(name, updated.as_bytes());
        let diff = must(repo.diff_worktree(name, &updated, doc_rev()));
        let hunk = diff.snapshot().hunks()[0].header().id();
        let tx = must(diff.stage_hunk(hunk));
        must(tx.execute(&repo, doc_rev));
        assert_eq!(
            temp.staged_bytes(name).as_deref(),
            Some(updated.as_bytes()),
            "hunk stage failed for literal path {name}"
        );
    }

    must(repo.unstage_paths(&names));
    let status = must(repo.status());
    for name in &names {
        let found = status
            .entries()
            .iter()
            .any(|entry| entry.path_bytes() == name.as_bytes());
        assert!(found, "status should report literal path {name}");
    }
}

#[test]
fn stage_paths_respects_gitattributes_and_executable_mode() {
    let temp = TempRepository::new();
    temp.write(
        ".gitattributes",
        b"*.sh text eol=lf\n*.crlf text eol=crlf\n",
    );
    temp.git_checked(&["add", "--", ".gitattributes"]);
    commit_all(&temp);

    temp.write("run.sh", b"#!/bin/sh\r\necho hi\r\n");
    temp.write("win.crlf", b"a\nb\n");

    let repo = must(GitCliRepo::open(&temp.root));
    must(repo.stage_paths(&["run.sh", "win.crlf"]));
    assert_eq!(
        temp.staged_bytes("run.sh").as_deref(),
        Some(b"#!/bin/sh\necho hi\n".as_slice())
    );
    assert_eq!(
        temp.staged_bytes("win.crlf").as_deref(),
        Some(b"a\nb\n".as_slice())
    );
    std::fs::remove_file(temp.root.join("win.crlf")).unwrap();
    temp.git_checked(&["checkout", "--", "win.crlf"]);
    assert_eq!(
        std::fs::read(temp.root.join("win.crlf")).ok().as_deref(),
        Some(b"a\r\nb\r\n".as_slice())
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = temp.root.join("run.sh");
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        must(repo.stage_paths(&["run.sh"]));
        assert_eq!(temp.staged_mode("run.sh"), Some(0o100755));
    }
}

#[test]
fn porcelain_v2_z_parses_real_conflict_ignored_and_rename() {
    let temp = TempRepository::new();
    temp.write(".gitignore", b"ignored.log\n");
    temp.write("ignored.log", b"skip\n");
    temp.write("orig name.txt", b"conflict base line\n");
    commit_all(&temp);

    temp.git_checked(&["checkout", "--quiet", "-b", "branch-a"]);
    temp.write("orig name.txt", b"branch a line\n");
    commit_all(&temp);

    temp.git_checked(&["checkout", "--quiet", "-"]);
    temp.write("orig name.txt", b"branch main line\n");
    commit_all(&temp);

    let merge = temp.git(&["merge", "branch-a"]);
    assert!(!merge.status.success(), "expected merge conflict");

    let repo = must(GitCliRepo::open(&temp.root));
    let real = must(repo.status_with_ignored(IgnoredEntries::Matching));
    assert!(real.entries().iter().any(
        |e| matches!(e, GitStatusEntry::Unmerged(u) if u.path_str() == Some("orig name.txt"))
    ));
    assert!(
        real.entries()
            .iter()
            .any(|e| matches!(e, GitStatusEntry::Ignored(p) if p == b"ignored.log"))
    );

    temp.git_checked(&["merge", "--abort"]);
    temp.write(
        "source file.txt",
        b"rename body line 1\nrename body line 2\n",
    );
    temp.git_checked(&["add", "--", "source file.txt"]);
    temp.git_checked(&["commit", "--quiet", "-m", "add rename source"]);
    temp.git_checked(&["mv", "--", "source file.txt", "renamed file.txt"]);
    let renamed = must(repo.status());
    assert!(renamed.entries().iter().any(|e| matches!(
        e,
        GitStatusEntry::Changed(c)
            if c.rename_or_copy().is_some_and(|(k, _)| k == 'R')
                && c.path_str() == Some("renamed file.txt")
                && c.orig_path_str() == Some("source file.txt")
    )));
}

#[test]
fn porcelain_v2_z_parses_headers_special_paths_and_rejects_malformed() {
    let oid_a = "a".repeat(40);
    let oid_b = "b".repeat(40);
    let oid_z = "0".repeat(40);
    let mut raw = Vec::new();
    for field in [
        format!("# branch.oid {oid_a}"),
        "# branch.head feat/g1".to_owned(),
        "# branch.upstream origin/feat/g1".to_owned(),
        "# branch.ab +3 -2".to_owned(),
        "# future.header ignored".to_owned(),
        format!("1 M. N... 100644 100644 100644 {oid_a} {oid_b} mod \"q\"\tfile.txt"),
        format!("2 R. N... 100644 100644 100644 {oid_a} {oid_b} R100 new name.txt"),
        "old name\nwith newline.txt".to_owned(),
        format!("u UU N... 100644 100644 100644 100644 {oid_a} {oid_b} {oid_z} conflict.txt"),
        "? untracked file.txt".to_owned(),
        "! ignored.log".to_owned(),
    ] {
        raw.extend_from_slice(field.as_bytes());
        raw.push(0);
    }

    let parsed = must(parse_porcelain_v2_z(&raw, ObjectFormat::Sha1));
    assert_eq!(
        parsed.branch().head_oid().map(GitObjectId::as_str),
        Some(oid_a.as_str())
    );
    assert_eq!(
        parsed.branch().head(),
        Some(&GitHeadState::Branch("feat/g1".to_owned()))
    );
    assert_eq!(parsed.branch().upstream(), Some("origin/feat/g1"));
    assert_eq!(parsed.branch().ahead(), Some(3));
    assert_eq!(parsed.branch().behind(), Some(2));
    assert_eq!(parsed.entries().len(), 5);
    assert!(matches!(
        &parsed.entries()[0],
        GitStatusEntry::Changed(c) if c.path_str() == Some("mod \"q\"\tfile.txt")
    ));
    assert!(matches!(
        &parsed.entries()[1],
        GitStatusEntry::Changed(c)
            if c.rename_or_copy() == Some(('R', 100))
                && c.path_str() == Some("new name.txt")
                && c.orig_path_str() == Some("old name\nwith newline.txt")
    ));
    assert!(matches!(
        &parsed.entries()[2],
        GitStatusEntry::Unmerged(u)
            if u.path_str() == Some("conflict.txt")
                && u.code().index() == 'U'
                && u.code().worktree() == 'U'
                && u.oids()[2].is_none()
    ));
    assert!(matches!(
        &parsed.entries()[3],
        GitStatusEntry::Untracked(p) if p == b"untracked file.txt"
    ));
    assert!(matches!(
        &parsed.entries()[4],
        GitStatusEntry::Ignored(p) if p == b"ignored.log"
    ));

    // Malformed unterminated record must fail cleanly.
    assert!(matches!(
        parse_porcelain_v2_z(b"? missing-nul", ObjectFormat::Sha1),
        Err(GitError::InvalidGitOutput { .. })
    ));
}

#[test]
fn concurrent_pipe_draining_handles_large_stdin_stdout_stderr_and_bounds() {
    let dir = std::env::temp_dir().join(format!("kode-git-pipes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let payload_size = 300 * 1024;
    let stdin_data = vec![b'x'; payload_size];

    let mut command = build_echo_both_command(payload_size);
    let output = must(run_process_bounded(
        &mut command,
        Path::new(&dir),
        Some(&stdin_data),
        OutputLimits {
            stdout: 2 * 1024 * 1024,
            stderr: 2 * 1024 * 1024,
        },
        "pipe-stress",
    ));
    assert!(output.status.success());
    assert!(output.stdout.len() >= payload_size);
    assert!(output.stderr.len() >= payload_size);

    // Exceeding output limit must return OutputTooLarge without hanging.
    let mut bounded_cmd = build_echo_both_command(payload_size);
    let err = run_process_bounded(
        &mut bounded_cmd,
        Path::new(&dir),
        Some(&stdin_data),
        OutputLimits {
            stdout: 1024,
            stderr: 2 * 1024 * 1024,
        },
        "pipe-limit",
    );
    assert!(matches!(
        err,
        Err(GitError::OutputTooLarge {
            stream: "stdout",
            limit: 1024,
            status: Some(0),
            ..
        })
    ));

    // Early child exit with BrokenPipe on stdin must preserve stderr diagnostics.
    let mut fail_cmd = Command::new("git");
    fail_cmd
        .current_dir(&dir)
        .args(["not-a-real-subcommand-g1"]);
    let mut big_input = Vec::with_capacity(payload_size);
    let _ = big_input.write_all(&stdin_data);
    let failed = must(run_process_bounded(
        &mut fail_cmd,
        Path::new(&dir),
        Some(&big_input),
        OutputLimits::default_git(),
        "pipe-broken",
    ));
    assert!(!failed.status.success());
    assert!(!failed.stderr.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

fn build_echo_both_command(bytes: usize) -> Command {
    #[cfg(windows)]
    {
        let script = format!(
            "$b = 'O' * {bytes}; $e = 'E' * {bytes}; \
             [Console]::Out.Write($b); [Console]::Out.Flush(); \
             [Console]::Error.Write($e); [Console]::Error.Flush(); \
             $null = [Console]::In.ReadToEnd()"
        );
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", &script]);
        cmd
    }
    #[cfg(not(windows))]
    {
        let script = format!(
            "head -c {bytes} /dev/zero | tr '\\0' 'O'; \
             head -c {bytes} /dev/zero | tr '\\0' 'E' >&2; \
             cat > /dev/null"
        );
        let mut cmd = Command::new("sh");
        cmd.args(["-c", &script]);
        cmd
    }
}
