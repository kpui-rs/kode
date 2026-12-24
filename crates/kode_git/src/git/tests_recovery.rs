// @author kongweiguang

//! B06 recovery tests: retained lock handles, initial-no-index restore, and ownership isolation.

use std::io::Write;

use super::publish::{
    TempArtifacts, fingerprint_bytes, restore_original_index, verify_handle_bytes_unchanged,
};
use super::tests_support::{TempRepository, commit_all, must};
use super::*;
use crate::DocumentRevision;

#[test]
fn restore_original_index_with_held_lock_preserves_continuity() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"original\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let repo = must(GitCliRepo::open(&temp.root));
    let original_bytes = std::fs::read(repo.index_path()).unwrap();

    // Simulate a newly published index whose bytes differ from original.
    temp.write("a.txt", b"published\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let published_bytes = std::fs::read(repo.index_path()).unwrap();
    let published_fp = must(fingerprint_bytes(&repo, Some(&published_bytes)));
    assert_ne!(original_bytes, published_bytes);

    // Hold our own exclusive retained index.lock before invoking restore_original_index.
    let mut artifacts = must(TempArtifacts::new(repo.index_path()));
    must(artifacts.acquire_exclusive_index_lock());
    let lock_file = artifacts
        .index_lock_file_mut()
        .expect("retained lock handle");
    lock_file.write_all(&published_bytes).unwrap();
    lock_file.sync_all().unwrap();

    assert!(artifacts.owns_index_lock);
    let result = restore_original_index(
        &repo,
        &mut artifacts,
        &Some(original_bytes.clone()),
        &published_fp,
    );
    assert_eq!(result, Ok(()));
    assert!(!artifacts.owns_index_lock);
    assert!(!artifacts.index_lock.exists());
    assert_eq!(std::fs::read(repo.index_path()).unwrap(), original_bytes);
}

#[test]
fn restore_original_index_reacquires_lock_and_respects_external_lock() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"original\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let repo = must(GitCliRepo::open(&temp.root));
    let original_bytes = std::fs::read(repo.index_path()).unwrap();

    temp.write("a.txt", b"published\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let published_bytes = std::fs::read(repo.index_path()).unwrap();
    let published_fp = must(fingerprint_bytes(&repo, Some(&published_bytes)));

    let mut artifacts = must(TempArtifacts::new(repo.index_path()));
    assert!(!artifacts.owns_index_lock);

    // External lock blocks fresh lock acquisition and is never touched.
    let external_sentinel = b"external-process-lock";
    std::fs::write(&artifacts.index_lock, external_sentinel).unwrap();
    let blocked = restore_original_index(
        &repo,
        &mut artifacts,
        &Some(original_bytes.clone()),
        &published_fp,
    );
    assert!(blocked.is_err());
    assert_eq!(
        std::fs::read(&artifacts.index_lock).unwrap(),
        external_sentinel
    );
    assert_eq!(std::fs::read(repo.index_path()).unwrap(), published_bytes);

    // Once external lock is gone, restore acquires a fresh lock and restores cleanly.
    std::fs::remove_file(&artifacts.index_lock).unwrap();
    let restored = restore_original_index(
        &repo,
        &mut artifacts,
        &Some(original_bytes.clone()),
        &published_fp,
    );
    assert_eq!(restored, Ok(()));
    assert!(!artifacts.index_lock.exists());
    assert_eq!(std::fs::read(repo.index_path()).unwrap(), original_bytes);
}

#[test]
fn restore_original_index_refuses_to_clobber_externally_replaced_index() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"original\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let repo = must(GitCliRepo::open(&temp.root));
    let original_bytes = std::fs::read(repo.index_path()).unwrap();

    temp.write("a.txt", b"published\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let published_fp = must(fingerprint_bytes(
        &repo,
        Some(&std::fs::read(repo.index_path()).unwrap()),
    ));

    // External writer replaces index before restore runs.
    temp.write("external.txt", b"external\n");
    temp.git_checked(&["add", "--", "external.txt"]);
    let external_index = std::fs::read(repo.index_path()).unwrap();

    // Refuse clobber when original was Some(bytes).
    let mut artifacts = must(TempArtifacts::new(repo.index_path()));
    let err_some =
        restore_original_index(&repo, &mut artifacts, &Some(original_bytes), &published_fp);
    assert!(err_some.is_err());
    assert_eq!(std::fs::read(repo.index_path()).unwrap(), external_index);
    assert!(!artifacts.index_lock.exists());

    // Refuse deletion when original was None (initial missing index).
    let mut artifacts_none = must(TempArtifacts::new(repo.index_path()));
    let err_none = restore_original_index(&repo, &mut artifacts_none, &None, &published_fp);
    assert!(err_none.is_err());
    assert_eq!(std::fs::read(repo.index_path()).unwrap(), external_index);
    assert!(!artifacts_none.index_lock.exists());
}

#[test]
fn restore_original_index_removes_initial_missing_index_under_exclusive_lock() {
    let temp = TempRepository::new();
    let repo = must(GitCliRepo::open(&temp.root));
    assert!(!repo.index_path().exists());

    temp.write("first.txt", b"hello\n");
    temp.git_checked(&["add", "--", "first.txt"]);
    let published_bytes = std::fs::read(repo.index_path()).unwrap();
    let published_fp = must(fingerprint_bytes(&repo, Some(&published_bytes)));

    // External lock prevents unlocked deletion of the newly created index.
    let mut artifacts = must(TempArtifacts::new(repo.index_path()));
    let sentinel = b"other-owner-lock";
    std::fs::write(&artifacts.index_lock, sentinel).unwrap();
    let blocked = restore_original_index(&repo, &mut artifacts, &None, &published_fp);
    assert!(blocked.is_err());
    assert!(repo.index_path().exists());
    assert_eq!(std::fs::read(&artifacts.index_lock).unwrap(), sentinel);

    // After external lock clears, restore acquires a fresh lock, verifies, removes index, unlocks.
    std::fs::remove_file(&artifacts.index_lock).unwrap();
    let restored = restore_original_index(&repo, &mut artifacts, &None, &published_fp);
    assert_eq!(restored, Ok(()));
    assert!(!repo.index_path().exists());
    assert!(!artifacts.index_lock.exists());
}

#[test]
fn active_owned_index_lock_resists_external_replacement() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"original\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let repo = must(GitCliRepo::open(&temp.root));
    let original_bytes = std::fs::read(repo.index_path()).unwrap();
    let published_fp = must(fingerprint_bytes(&repo, Some(&original_bytes)));

    let mut artifacts = must(TempArtifacts::new(repo.index_path()));
    must(artifacts.acquire_exclusive_index_lock());
    let lock_file = artifacts
        .index_lock_file_mut()
        .expect("retained lock handle");
    lock_file.write_all(b"our-lock-payload").unwrap();
    lock_file.sync_all().unwrap();
    let lock_path = artifacts.index_lock.clone();

    #[cfg(windows)]
    {
        // With FILE_SHARE_READ held, Windows rejects external deletion and overwrite outright.
        assert!(std::fs::remove_file(&lock_path).is_err());
        assert!(std::fs::write(&lock_path, b"hijack").is_err());
        assert_eq!(std::fs::read(&lock_path).unwrap(), b"our-lock-payload");
        drop(artifacts);
        assert!(!lock_path.exists());
        let _ = published_fp;
    }

    #[cfg(unix)]
    {
        std::fs::remove_file(&lock_path).unwrap();
        let hijacker = b"external-replacement-lock-bytes";
        std::fs::write(&lock_path, hijacker).unwrap();

        let err =
            restore_original_index(&repo, &mut artifacts, &Some(original_bytes), &published_fp);
        assert!(err.is_err());
        drop(artifacts);
        assert_eq!(std::fs::read(&lock_path).unwrap(), hijacker);
    }
}

#[test]
fn partial_write_lock_is_cleaned_up_on_drop() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"base\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let repo = must(GitCliRepo::open(&temp.root));

    let mut artifacts = must(TempArtifacts::new(repo.index_path()));
    must(artifacts.acquire_exclusive_index_lock());
    let lock_path = artifacts.index_lock.clone();
    let lock_file = artifacts
        .index_lock_file_mut()
        .expect("retained lock handle");
    // Simulate a partial write whose length and contents differ from creation state.
    lock_file.write_all(b"partial-unflushed-bytes").unwrap();
    assert!(lock_path.exists());

    drop(artifacts);
    assert!(!lock_path.exists());
}

#[test]
fn cleanup_temp_files_and_drop_never_delete_unowned_temp_index_lock() {
    let temp = TempRepository::new();
    temp.write("a.txt", b"base\n");
    temp.git_checked(&["add", "--", "a.txt"]);
    let repo = must(GitCliRepo::open(&temp.root));

    let mut artifacts = must(TempArtifacts::new(repo.index_path()));
    let temp_index = artifacts.temp_index.clone();
    let temp_lock = artifacts.temp_index_lock.clone();
    let sentinel = b"external-temp-lock";
    std::fs::write(&temp_lock, sentinel).unwrap();

    // Successful cleanup path must remove our temp_index and leave temp_index.lock untouched.
    must(artifacts.cleanup_temp_files());
    assert!(!temp_index.exists());
    assert_eq!(std::fs::read(&temp_lock).unwrap(), sentinel);

    drop(artifacts);
    assert_eq!(std::fs::read(&temp_lock).unwrap(), sentinel);
}

#[test]
fn verify_handle_bytes_unchanged_rejects_in_place_rewrite() {
    let temp = TempRepository::new();
    let path = temp.root.join("index-inplace");
    let initial = b"original-index-bytes";
    std::fs::write(&path, initial).unwrap();

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    assert_eq!(
        verify_handle_bytes_unchanged(&mut file, &path, initial),
        Ok(())
    );

    // Simulate an in-place truncate and rewrite preserving the same physical file identity.
    file.set_len(0).unwrap();
    file.write_all(b"tampered-index-bytes").unwrap();
    file.sync_all().unwrap();

    let err = verify_handle_bytes_unchanged(&mut file, &path, initial);
    assert!(err.is_err(), "expected mismatch after in-place rewrite");
    assert!(
        err.unwrap_err().contains("changed in place"),
        "expected explicit in-place change error"
    );
}

#[test]
fn substituted_temp_index_is_preserved_on_cleanup() {
    let temp = TempRepository::new();
    temp.write("file.txt", b"line1\nline2\n");
    commit_all(&temp);
    temp.write("file.txt", b"line1\nline2-staged\n");

    let repo = must(GitCliRepo::open(&temp.root));
    let diff = must(repo.diff_worktree(
        "file.txt",
        "line1\nline2-staged\n",
        DocumentRevision::new(303),
    ));
    let hunk = diff.snapshot().hunks()[0].header().id();
    let tx = must(diff.stage_hunk(hunk));

    let git_dir = repo.git_dir().to_path_buf();
    let sentinel = b"foreign-substituted-temp-index";
    let mut substituted_path = None;
    let outcome = must(tx.execute_with_hook(
        &repo,
        || DocumentRevision::new(303),
        || {
            for entry in std::fs::read_dir(&git_dir).unwrap() {
                let entry = entry.unwrap();
                if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".kode-tmp-")
                {
                    let candidate = entry.path().join("index");
                    if candidate.is_file() {
                        // Replace with a brand-new file so its physical identity changes.
                        std::fs::remove_file(&candidate).unwrap();
                        std::fs::write(&candidate, sentinel).unwrap();
                        substituted_path = Some(candidate);
                    }
                }
            }
            Ok(())
        },
    ));
    assert!(outcome.staged_blob().is_some());
    let candidate = substituted_path.expect("expected preflight temp index inside .kode-tmp-*");
    assert_eq!(
        std::fs::read(&candidate).unwrap(),
        sentinel,
        "substituted temp index must not be deleted by cleanup"
    );
    assert!(
        candidate.parent().unwrap().is_dir(),
        "non-empty temp directory must be preserved"
    );

    // Clean up test artifact explicitly after verifying preservation.
    let _ = std::fs::remove_dir_all(candidate.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn windows_physical_identity_containment_handles_differently_cased_ancestor() {
    use std::path::PathBuf;

    use super::registry::{WorkspaceContainment, classify_workspace_containment};

    let outer = TempRepository::new();
    let ws_dir = outer.root.join("workspace");
    let sibling_dir = outer.root.join("sibling");
    std::fs::create_dir_all(&ws_dir).unwrap();
    std::fs::create_dir_all(&sibling_dir).unwrap();
    outer.write("workspace/inside.txt", b"inside\n");
    outer.write("sibling/secret.txt", b"secret\n");
    commit_all(&outer);

    let ws_canon = std::fs::canonicalize(&ws_dir).unwrap();
    let upper_ws = ws_canon
        .parent()
        .unwrap()
        .to_str()
        .unwrap()
        .trim_start_matches(r"\\?\");
    let upper_child = PathBuf::from(upper_ws)
        .join("WORKSPACE")
        .join("link")
        .join("secret.txt");
    assert_eq!(
        classify_workspace_containment(&upper_child, &ws_canon),
        WorkspaceContainment::Inside(PathBuf::from(r"link\secret.txt"))
    );

    let sibling_child = sibling_dir.join("secret.txt");
    assert_eq!(
        classify_workspace_containment(&sibling_child, &ws_canon),
        WorkspaceContainment::Outside
    );

    let parent_escape = outer
        .root
        .join("sibling")
        .join("..")
        .join("workspace")
        .join("inside.txt");
    assert_eq!(
        classify_workspace_containment(&parent_escape, &ws_canon),
        WorkspaceContainment::Ambiguous
    );

    // Append literal `..` so `PathBuf::join("..")` does not normalize verbatim Windows prefixes.
    let mut matching_raw = ws_canon.as_os_str().to_os_string();
    matching_raw.push(r"\..\sibling\secret.txt");
    let matching_prefix_escape = PathBuf::from(matching_raw);
    assert_eq!(
        classify_workspace_containment(&matching_prefix_escape, &ws_canon),
        WorkspaceContainment::Ambiguous
    );

    let mut cased_raw = PathBuf::from(upper_ws).join("WORKSPACE").into_os_string();
    cased_raw.push(r"\..\sibling\secret.txt");
    let cased_prefix_escape = PathBuf::from(cased_raw);
    assert_eq!(
        classify_workspace_containment(&cased_prefix_escape, &ws_canon),
        WorkspaceContainment::Ambiguous
    );

    let mut registry = must(RepoRegistry::discover(&ws_dir));
    assert_eq!(registry.resolve_path(&matching_prefix_escape), None);
    assert_eq!(must(registry.locate_path(&matching_prefix_escape)), None);
    assert_eq!(registry.resolve_path(&cased_prefix_escape), None);
    assert_eq!(must(registry.locate_path(&cased_prefix_escape)), None);

    assert_eq!(
        classify_workspace_containment(
            std::path::Path::new(r"C:\Repo\Workspace\..\Sibling\file.txt"),
            std::path::Path::new(r"C:\Repo\Workspace"),
        ),
        WorkspaceContainment::Ambiguous
    );

    let link_dir = ws_dir.join("link");
    if std::os::windows::fs::symlink_dir(&sibling_dir, &link_dir).is_ok() {
        let loc = must(registry.locate_path(&upper_child))
            .expect("differently-cased ancestor stays anchored to workspace");
        assert_eq!(loc.repo_rel_path(), "workspace/link/secret.txt");
    }
}

#[test]
fn parent_dir_matching_prefix_escape_is_ambiguous_and_bounded() {
    use std::path::Path;

    use super::registry::{
        WorkspaceContainment, classify_workspace_containment, preserve_symlinks_under,
    };

    let outer = TempRepository::new();
    let ws_dir = outer.root.join("workspace");
    let sibling_dir = outer.root.join("sibling");
    std::fs::create_dir_all(&ws_dir).unwrap();
    std::fs::create_dir_all(&sibling_dir).unwrap();
    outer.write("workspace/inside.txt", b"inside\n");
    outer.write("sibling/file.txt", b"sibling\n");
    commit_all(&outer);

    let ws_canon = std::fs::canonicalize(&ws_dir).unwrap();
    let sep = std::path::MAIN_SEPARATOR_STR;
    // Append literal `..` so `PathBuf::join("..")` does not normalize verbatim Windows prefixes.
    let mut escape_raw = ws_canon.as_os_str().to_os_string();
    escape_raw.push(format!("{sep}..{sep}sibling{sep}file.txt"));
    let escape = std::path::PathBuf::from(escape_raw);
    assert_eq!(
        classify_workspace_containment(&escape, &ws_canon),
        WorkspaceContainment::Ambiguous
    );

    let mut registry = must(RepoRegistry::discover(&ws_dir));
    assert_eq!(registry.resolve_path(&escape), None);
    assert_eq!(must(registry.locate_path(&escape)), None);

    let bounded = preserve_symlinks_under(&ws_canon, Path::new("../sibling/file.txt"));
    assert!(
        bounded.starts_with(&ws_canon),
        "preserve_symlinks_under must never pop above canonical root: {}",
        bounded.display()
    );
}

#[cfg(windows)]
#[test]
fn relative_parent_dir_escape_is_rejected_before_join() {
    let outer = TempRepository::new();
    let ws_dir = outer.root.join("workspace");
    let sibling_dir = outer.root.join("sibling");
    std::fs::create_dir_all(&ws_dir).unwrap();
    std::fs::create_dir_all(&sibling_dir).unwrap();
    outer.write("workspace/inside.txt", b"inside\n");
    outer.write("sibling/secret.txt", b"secret\n");
    commit_all(&outer);

    let mut registry = must(RepoRegistry::discover(&ws_dir));
    let rel_escape = std::path::Path::new(r"..\sibling\secret.txt");
    assert_eq!(registry.resolve_path(rel_escape), None);
    assert_eq!(must(registry.locate_path(rel_escape)), None);
}
