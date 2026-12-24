// @author kongweiguang

//! Regression tests for Wave 5 WP-G1 audit findings (P0 #1-#3, P1 #4-#11, P2 #12-#15).

use std::path::Path;
use std::process::Command;

use super::command::{
    OutputLimits, clear_inherited_git_env, git_compatible_path, run_process_bounded,
};
use super::publish::physical_identity_of_path;
use super::status::parse_porcelain_v2_z;
use super::tests_support::{TempRepository, commit_all, must};
use super::*;
use crate::DocumentRevision;

fn doc_rev() -> DocumentRevision {
    DocumentRevision::new(202)
}

#[test]
fn temp_index_tamper_after_preflight_cannot_affect_published_index() {
    let temp = TempRepository::new();
    temp.write("file.txt", b"line1\nline2\n");
    commit_all(&temp);
    temp.write("file.txt", b"line1\nline2-staged\n");

    let repo = must(GitCliRepo::open(&temp.root));
    let diff = must(repo.diff_worktree("file.txt", "line1\nline2-staged\n", doc_rev()));
    let hunk = diff.snapshot().hunks()[0].header().id();
    let tx = must(diff.stage_hunk(hunk));

    // Overwrite any temp index inside `.kode-tmp-*` created during preflight before lock acquire.
    let git_dir = repo.git_dir().to_path_buf();
    let mut tampered = false;
    let outcome = must(tx.execute_with_hook(&repo, doc_rev, || {
        for entry in std::fs::read_dir(&git_dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with(".kode-tmp-") {
                let candidate = entry.path().join("index");
                if candidate.is_file() {
                    std::fs::write(&candidate, b"corrupt-tampered-index-bytes").unwrap();
                    tampered = true;
                }
            }
        }
        Ok(())
    }));
    assert!(tampered, "expected preflight temp index inside .kode-tmp-*");
    assert!(outcome.staged_blob().is_some());
    assert_eq!(
        temp.staged_bytes("file.txt").as_deref(),
        Some(b"line1\nline2-staged\n".as_slice())
    );
}

#[test]
fn unborn_head_unstage_succeeds_for_partially_staged_file() {
    let temp = TempRepository::new();
    let repo = must(GitCliRepo::open(&temp.root));

    // Stage version A, then modify worktree to version B on an unborn HEAD.
    temp.write("partial.txt", b"version-a\n");
    must(repo.stage_paths(&["partial.txt"]));
    assert_eq!(
        temp.staged_bytes("partial.txt").as_deref(),
        Some(b"version-a\n".as_slice())
    );
    temp.write("partial.txt", b"version-b\n");

    must(repo.unstage_paths(&["partial.txt"]));
    assert!(!temp.is_staged("partial.txt"));
    assert_eq!(
        std::fs::read(temp.root.join("partial.txt")).unwrap(),
        b"version-b\n"
    );
}

#[test]
fn branch_literally_named_detached_is_not_reported_as_detached_head() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"hello\n");
    commit_all(&temp);
    temp.git_checked(&["checkout", "--quiet", "-b", "(detached)"]);

    let repo = must(GitCliRepo::open(&temp.root));
    let status = must(repo.status());
    assert_eq!(
        status.branch().head(),
        Some(&GitHeadState::Branch("(detached)".to_owned()))
    );
    assert_eq!(
        status.branch().head_raw_bytes(),
        Some(b"(detached)".as_slice())
    );
}

#[test]
fn non_utf8_branch_and_upstream_headers_preserve_raw_bytes_without_failing() {
    let oid = "a".repeat(40);
    let mut raw = Vec::new();
    raw.extend_from_slice(format!("# branch.oid {oid}").as_bytes());
    raw.push(0);
    raw.extend_from_slice(b"# branch.head feat/\xffname");
    raw.push(0);
    raw.extend_from_slice(b"# branch.upstream origin/feat/\xfeup");
    raw.push(0);
    raw.extend_from_slice(b"? ok.txt");
    raw.push(0);

    let parsed = must(parse_porcelain_v2_z(&raw, ObjectFormat::Sha1));
    assert_eq!(
        parsed.branch().head_raw_bytes(),
        Some(b"feat/\xffname".as_slice())
    );
    assert_eq!(
        parsed.branch().upstream_raw_bytes(),
        Some(b"origin/feat/\xfeup".as_slice())
    );
    assert!(matches!(
        parsed.branch().head(),
        Some(GitHeadState::Branch(_))
    ));
    assert_eq!(parsed.entries().len(), 1);
}

#[test]
fn output_too_large_preserves_exit_status_and_bounded_stderr() {
    let dir = std::env::temp_dir().join(format!("kode-git-overflow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("powershell");
        c.args([
            "-NoProfile",
            "-Command",
            "[Console]::Error.Write('E' * 4096); [Console]::Error.Flush(); exit 128",
        ]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.args(["-c", "head -c 4096 /dev/zero | tr '\\0' 'E' >&2; exit 128"]);
        c
    };

    let err = run_process_bounded(
        &mut cmd,
        Path::new(&dir),
        None,
        OutputLimits {
            stdout: 4096,
            stderr: 64,
        },
        "overflow-status",
    );
    match err {
        Err(GitError::OutputTooLarge {
            stream: "stderr",
            limit: 64,
            status: Some(128),
            stderr,
            ..
        }) => {
            assert_eq!(stderr.len(), 64);
            assert!(stderr.bytes().all(|b| b == b'E'));
        }
        other => panic!("expected OutputTooLarge with status 128 and 64B stderr, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn inherited_local_git_env_vars_are_cleared() {
    let mut cmd = Command::new("git");
    cmd.env("GIT_OBJECT_DIRECTORY", "/external/objects")
        .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", "/external/alt")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.bare")
        .env("GIT_CONFIG_VALUE_0", "true")
        .env("GIT_NAMESPACE", "ns")
        .env("GIT_SUPER_PREFIX", "sub/")
        .env("GIT_GLOB_PATHSPECS", "1");

    clear_inherited_git_env(&mut cmd);
    for (key, value) in cmd.get_envs() {
        let key_str = key.to_string_lossy();
        if matches!(
            key_str.as_ref(),
            "GIT_OBJECT_DIRECTORY"
                | "GIT_ALTERNATE_OBJECT_DIRECTORIES"
                | "GIT_CONFIG_COUNT"
                | "GIT_CONFIG_KEY_0"
                | "GIT_CONFIG_VALUE_0"
                | "GIT_NAMESPACE"
                | "GIT_SUPER_PREFIX"
                | "GIT_GLOB_PATHSPECS"
        ) {
            assert!(value.is_none(), "expected {key_str} to be removed");
        }
    }
}

#[test]
fn symlink_to_external_repo_does_not_auto_register_external_repo() {
    let ws = TempRepository::new();
    let external = TempRepository::new();
    external.write("secret.txt", b"external\n");
    commit_all(&external);
    ws.write("inside.txt", b"inside\n");
    commit_all(&ws);

    let link_path = ws.root.join("link.txt");
    let dir_link_path = ws.root.join("ext_dir");
    #[cfg(unix)]
    let created = std::os::unix::fs::symlink(external.root.join("secret.txt"), &link_path).is_ok()
        && std::os::unix::fs::symlink(&external.root, &dir_link_path).is_ok();
    #[cfg(windows)]
    let created = std::os::windows::fs::symlink_file(external.root.join("secret.txt"), &link_path)
        .is_ok()
        && std::os::windows::fs::symlink_dir(&external.root, &dir_link_path).is_ok();

    if !created {
        // Windows hosts without Developer Mode may disallow creating symlinks.
        return;
    }

    let mut registry = must(RepoRegistry::discover(&ws.root));
    assert_eq!(registry.len(), 1);
    let ws_id = registry.repos()[0].id();

    let file_loc = must(registry.locate_path(&link_path)).expect("symlink stays in workspace");
    assert_eq!(file_loc.repo_id(), ws_id);
    assert_eq!(file_loc.repo_rel_path(), "link.txt");
    assert_eq!(registry.len(), 1);

    let dir_loc = must(registry.locate_path(dir_link_path.join("secret.txt")))
        .expect("symlink dir child stays anchored to workspace");
    assert_eq!(dir_loc.repo_id(), ws_id);
    assert_eq!(dir_loc.repo_rel_path(), "ext_dir/secret.txt");
    assert_eq!(registry.len(), 1);
}

#[test]
fn physical_identity_distinguishes_distinct_empty_files() {
    let temp = TempRepository::new();
    let a = temp.root.join("empty-a.lock");
    let b = temp.root.join("empty-b.lock");
    std::fs::write(&a, b"").unwrap();
    std::fs::write(&b, b"").unwrap();
    // Keep file A open while inspecting B so Unix filesystems cannot reuse A's inode.
    let file_a = std::fs::File::open(&a).unwrap();
    let id_a = must(physical_identity_of_path(&a));
    let file_b = std::fs::File::open(&b).unwrap();
    let id_b = must(physical_identity_of_path(&b));
    assert!(id_a.volume_serial != 0 || id_a.file_index != 0);
    assert!(id_b.volume_serial != 0 || id_b.file_index != 0);
    assert!(
        id_a.volume_serial != id_b.volume_serial || id_a.file_index != id_b.file_index,
        "distinct live files must report distinct physical identities"
    );
    drop(file_b);
    drop(file_a);
}

#[test]
fn unstage_paths_after_first_commit_does_not_stage_deletion() {
    let temp = TempRepository::new();
    let repo = must(GitCliRepo::open(&temp.root));
    temp.write("first.txt", b"committed-v1\n");
    must(repo.stage_paths(&["first.txt"]));
    commit_all(&temp);
    // Modify worktree after the first commit and invoke unstage_paths.
    temp.write("first.txt", b"worktree-v2\n");
    must(repo.unstage_paths(&["first.txt"]));
    assert_eq!(
        temp.staged_bytes("first.txt").as_deref(),
        Some(b"committed-v1\n".as_slice())
    );
    assert_eq!(
        std::fs::read(temp.root.join("first.txt")).unwrap(),
        b"worktree-v2\n"
    );
}

#[test]
fn head_oid_rejects_damaged_symbolic_branch_instead_of_unborn() {
    let temp = TempRepository::new();
    let repo = must(GitCliRepo::open(&temp.root));
    assert_eq!(must(repo.head_oid()), None);

    let sym = temp.git_checked(&["symbolic-ref", "--quiet", "HEAD"]);
    let ref_name = String::from_utf8(sym).unwrap().trim().to_owned();
    let ref_path = repo.common_dir().join(&ref_name);
    if let Some(parent) = ref_path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&ref_path, b"corrupt-not-an-oid\n").unwrap();
    assert!(
        repo.head_oid().is_err(),
        "corrupt symbolic branch must fail instead of looking unborn"
    );
}

#[cfg(windows)]
#[test]
fn ordinary_windows_path_preserves_symlink_containment_under_enclosing_repo() {
    let outer = TempRepository::new();
    let ws_dir = outer.root.join("workspace");
    let sibling_dir = outer.root.join("sibling");
    std::fs::create_dir_all(&ws_dir).unwrap();
    std::fs::create_dir_all(&sibling_dir).unwrap();
    outer.write("workspace/inside.txt", b"inside\n");
    outer.write("sibling/secret.txt", b"secret\n");
    commit_all(&outer);

    let link_dir = ws_dir.join("link");
    if std::os::windows::fs::symlink_dir(&sibling_dir, &link_dir).is_err() {
        return;
    }

    let mut registry = must(RepoRegistry::discover(&ws_dir));
    let raw_target = link_dir.join("secret.txt");
    let ordinary = raw_target
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(|s| {
            let mut chars = s.chars();
            let first = chars.next().unwrap().to_ascii_lowercase();
            std::path::PathBuf::from(format!("{first}{}", chars.as_str()))
        })
        .unwrap_or(raw_target);

    let loc = must(registry.locate_path(&ordinary)).expect("symlink stays inside workspace");
    assert_eq!(loc.repo_rel_path(), "workspace/link/secret.txt");
}

#[cfg(windows)]
#[test]
fn windows_strip_workspace_prefix_handles_verbatim_and_drive_case() {
    use super::registry::strip_workspace_prefix;

    let root = Path::new(r"\\?\C:\repo\workspace");
    assert_eq!(
        strip_workspace_prefix(Path::new(r"C:\repo\workspace\link\file.txt"), root),
        Some(std::path::PathBuf::from(r"link\file.txt"))
    );
    assert_eq!(
        strip_workspace_prefix(Path::new(r"c:\repo\workspace\.\link\file.txt"), root),
        Some(std::path::PathBuf::from(r"link\file.txt"))
    );
    assert_eq!(
        strip_workspace_prefix(Path::new(r"C:\repo\workspace_other\file.txt"), root),
        None
    );
    assert_eq!(
        strip_workspace_prefix(
            Path::new(r"\\srv\share\workspace\file.txt"),
            Path::new(r"\\?\UNC\srv\share\workspace")
        ),
        Some(std::path::PathBuf::from("file.txt"))
    );
    assert_eq!(
        strip_workspace_prefix(
            Path::new(r"\\?\Volume{00000000-0000-0000-0000-000000000000}\workspace\file.txt"),
            root
        ),
        None
    );
}

#[test]
fn temp_artifacts_failed_rename_keeps_owned_lock_handle_alive() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"base\n");
    commit_all(&temp);
    let repo = must(GitCliRepo::open(&temp.root));

    let mut artifacts = must(publish::TempArtifacts::new(repo.index_path()));
    assert!(artifacts.temp_dir.is_dir());
    assert_eq!(
        artifacts.temp_index.parent(),
        Some(artifacts.temp_dir.as_path())
    );
    must(artifacts.acquire_exclusive_index_lock());
    let lock_path = artifacts.index_lock.clone();

    // Target path inside a missing directory guarantees rename fails while lock remains valid.
    let bad_target = temp.root.join("nonexistent-dir").join("target");
    assert!(
        artifacts
            .publish_owned_index_lock_for_test(&bad_target)
            .is_err()
    );
    assert!(
        artifacts.owns_index_lock,
        "surviving owned lock must remain active after failed rename"
    );
    assert!(lock_path.exists());

    drop(artifacts);
    assert!(!lock_path.exists());
}

#[cfg(windows)]
#[test]
fn windows_git_compatible_path_rejects_semantic_changing_verbatim_strips() {
    assert_eq!(
        git_compatible_path(Path::new(r"\\?\C:\repo\dir"))
            .unwrap()
            .to_str(),
        Some(r"C:\repo\dir")
    );
    assert!(matches!(
        git_compatible_path(Path::new(r"\\?\C:\repo\trailing.")),
        Err(GitError::InvalidPath)
    ));
    assert!(matches!(
        git_compatible_path(Path::new(r"\\?\C:\repo\trailing ")),
        Err(GitError::InvalidPath)
    ));
    assert!(matches!(
        git_compatible_path(Path::new(r"\\?\C:\repo\NUL")),
        Err(GitError::InvalidPath)
    ));
    assert!(matches!(
        git_compatible_path(Path::new(
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\repo"
        )),
        Err(GitError::InvalidPath)
    ));
    let long = format!(r"\\?\C:\{}", "a".repeat(270));
    assert!(matches!(
        git_compatible_path(Path::new(&long)),
        Err(GitError::InvalidPath)
    ));
}

#[cfg(not(windows))]
#[test]
fn git_compatible_path_preserves_non_windows_paths() {
    assert_eq!(
        git_compatible_path(Path::new("/tmp/repo")).unwrap(),
        Path::new("/tmp/repo").as_os_str()
    );
}
