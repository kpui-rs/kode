// @author kongweiguang

//! Workspace projection and persistent row-key tests.

mod generation_tests;

use super::{FsChangeEvent, FsEntry, GitFileStatus, WorkspaceTree};
use crate::workspace::WorkspaceFs;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

#[derive(Debug, Default)]
struct MemoryFs {
    dirs: Mutex<HashMap<String, Vec<FsEntry>>>,
    files: Mutex<HashMap<String, Vec<u8>>>,
}

impl MemoryFs {
    /// Creates a synthetic directory tree with many files distributed across direct parents.
    fn hundred_thousand() -> Self {
        let mut dirs = HashMap::new();
        let mut files = HashMap::new();
        let mut roots = Vec::new();
        for directory in 0..100 {
            let dir = format!("dir_{directory:03}");
            roots.push(FsEntry::new(dir.clone(), true, 0));
            let children = (0..1_000)
                .map(|file| FsEntry::new(format!("file_{file:04}.rs"), false, 10))
                .collect();
            dirs.insert(dir.clone(), children);
            for file in 0..1_000 {
                files.insert(format!("{dir}/file_{file:04}.rs"), b"source".to_vec());
            }
        }
        dirs.insert(String::new(), roots);
        Self {
            dirs: Mutex::new(dirs),
            files: Mutex::new(files),
        }
    }

    /// Adds one file to an existing synthetic directory.
    fn add_file(&self, directory: &str, name: &str) {
        if let Ok(mut dirs) = self.dirs.lock() {
            dirs.entry(directory.to_owned())
                .or_default()
                .push(FsEntry::new(name, false, 3));
        }
        if let Ok(mut files) = self.files.lock() {
            let path = if directory.is_empty() {
                name.to_owned()
            } else {
                format!("{directory}/{name}")
            };
            files.insert(path, b"new".to_vec());
        }
    }

    /// Renames one root file in the injected filesystem.
    fn rename_file(&self, from: &str, to: &str) {
        if let Ok(mut dirs) = self.dirs.lock()
            && let Some(children) = dirs.get_mut("")
        {
            children.retain(|entry| entry.name() != from);
            children.push(FsEntry::new(to, false, 3));
        }
        if let Ok(mut files) = self.files.lock()
            && let Some(contents) = files.remove(from)
        {
            files.insert(to.to_owned(), contents);
        }
    }
}

impl WorkspaceFs for MemoryFs {
    /// Returns the requested direct children without traversing descendants.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        let dirs = self
            .dirs
            .lock()
            .map_err(|_| io::Error::other("directory lock poisoned"))?;
        Ok(dirs.get(relative_dir).cloned().unwrap_or_default())
    }

    /// Returns one file body or a normal not-found error for directory paths.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        let files = self
            .files
            .lock()
            .map_err(|_| io::Error::other("file lock poisoned"))?;
        files
            .get(relative_path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing file"))
    }
}

/// Verifies 100,000 descendants remain unopened until their direct parent expands.
#[test]
fn expands_only_requested_directory_and_keeps_keys_after_incremental_updates() {
    let fs = Arc::new(MemoryFs::hundred_thousand());
    let mut workspace = WorkspaceTree::new("workspace", fs.clone())
        .unwrap_or_else(|error| panic!("workspace construction failed: {error}"));
    assert_eq!(workspace.known_paths().len(), 1);
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root expansion failed: {error}"));
    assert_eq!(workspace.known_paths().len(), 101);
    assert!(!workspace.is_loaded("dir_000"));
    workspace
        .expand_dir("dir_000")
        .unwrap_or_else(|error| panic!("directory expansion failed: {error}"));
    assert_eq!(workspace.known_paths().len(), 1_101);
    let stable = workspace.row_key("dir_000/file_0000.rs");
    assert!(stable.is_some());
    fs.add_file("dir_000", "extra.rs");
    workspace
        .apply_change_batch(&[FsChangeEvent::Created("dir_000/extra.rs".to_owned())])
        .unwrap_or_else(|error| panic!("create sync failed: {error}"));
    assert_eq!(workspace.row_key("dir_000/file_0000.rs"), stable);
    assert!(workspace.row_key("dir_000/extra.rs").is_some());
    workspace
        .set_git_status("dir_000/file_0000.rs", GitFileStatus::Modified)
        .unwrap_or_else(|error| panic!("status update failed: {error}"));
    assert_eq!(workspace.row_key("dir_000/file_0000.rs"), stable);
    assert_eq!(
        workspace
            .entry("dir_000/file_0000.rs")
            .and_then(|entry| entry.badge_text()),
        Some("M")
    );
}

/// Verifies rename invalidates Git badges and stable keys survive path recreation.
#[test]
fn rename_sync_invalidates_status_and_reuses_path_keys_on_recreation() {
    let fs = Arc::new(MemoryFs::default());
    if let Ok(mut dirs) = fs.dirs.lock() {
        dirs.insert(String::new(), vec![FsEntry::new("a.txt", false, 1)]);
    }
    let mut workspace = WorkspaceTree::new("workspace", fs.clone())
        .unwrap_or_else(|error| panic!("workspace construction failed: {error}"));
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root expansion failed: {error}"));
    let original = workspace.row_key("a.txt");
    workspace
        .set_git_status("a.txt", GitFileStatus::Modified)
        .unwrap_or_else(|error| panic!("status update failed: {error}"));
    fs.rename_file("a.txt", "b.txt");
    workspace
        .apply_change_batch(&[FsChangeEvent::Renamed {
            from: "a.txt".to_owned(),
            to: "b.txt".to_owned(),
        }])
        .unwrap_or_else(|error| panic!("rename sync failed: {error}"));
    assert!(workspace.entry("a.txt").is_none());
    assert_ne!(workspace.row_key("b.txt"), original);
    assert_eq!(
        workspace.entry("b.txt").map(|entry| entry.status()),
        Some(GitFileStatus::Clean)
    );
    fs.add_file("", "a.txt");
    workspace
        .apply_change_batch(&[FsChangeEvent::Created("a.txt".to_owned())])
        .unwrap_or_else(|error| panic!("recreated path sync failed: {error}"));
    assert_eq!(workspace.row_key("a.txt"), original);
}
