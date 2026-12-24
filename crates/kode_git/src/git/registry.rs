// @author kongweiguang

//! Multi-repository topology registry mapping workspace paths to their owning Git worktrees.

mod paths;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::command::normalize_repo_path_os;
use super::error::GitError;
use super::identity::ObjectFormat;
use super::repo::GitCliRepo;
#[cfg(not(test))]
use paths::{WorkspaceContainment, classify_workspace_containment, preserve_symlinks_under};
#[cfg(test)]
pub(in crate::git) use paths::{
    WorkspaceContainment, classify_workspace_containment, preserve_symlinks_under,
    strip_workspace_prefix,
};
use paths::{
    existing_directory_within, has_parent_dir, normalize_directory,
    normalize_preserving_symlink_leaf,
};

/// Stable identifier assigned to each unique Git worktree registered in a [`RepoRegistry`].
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepoId(u64);

impl RepoId {
    /// Constructs a repository identifier from a 64-bit integer (`0` is unassigned).
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying 64-bit identifier.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns `true` when this identifier refers to a registered repository.
    #[must_use]
    pub const fn is_defined(self) -> bool {
        self.0 != 0
    }
}

/// Immutable topology metadata for one registered Git worktree.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoInfo {
    id: RepoId,
    worktree_root: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
    hash_format: ObjectFormat,
    is_linked_worktree: bool,
}

impl RepoInfo {
    /// Returns the registry-scoped repository identifier.
    #[must_use]
    pub const fn id(&self) -> RepoId {
        self.id
    }

    /// Returns the canonical worktree root directory.
    #[must_use]
    pub fn worktree_root(&self) -> &Path {
        &self.worktree_root
    }

    /// Returns the worktree-specific Git metadata directory.
    #[must_use]
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Returns the shared common Git directory across linked worktrees.
    #[must_use]
    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }

    /// Returns the object hash format (`Sha1` or `Sha256`) used by this repository.
    #[must_use]
    pub const fn hash_format(&self) -> ObjectFormat {
        self.hash_format
    }

    /// Returns `true` when this entry represents a linked `git worktree`.
    #[must_use]
    pub const fn is_linked_worktree(&self) -> bool {
        self.is_linked_worktree
    }
}

/// Result of resolving a filesystem path to its deepest owning Git worktree.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoLocation {
    repo_id: RepoId,
    worktree_root: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
    repo_rel_path: String,
    repo_rel_path_os: PathBuf,
    hash_format: ObjectFormat,
}

impl RepoLocation {
    /// Returns the owning repository identifier.
    #[must_use]
    pub const fn repo_id(&self) -> RepoId {
        self.repo_id
    }

    /// Returns the owning repository's canonical worktree root.
    #[must_use]
    pub fn worktree_root(&self) -> &Path {
        &self.worktree_root
    }

    /// Returns the owning worktree's Git directory.
    #[must_use]
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// Returns the owning repository's common Git directory.
    #[must_use]
    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }

    /// Returns the slash-separated display path relative to `worktree_root` (`""` for the root).
    #[must_use]
    pub fn repo_rel_path(&self) -> &str {
        &self.repo_rel_path
    }

    /// Returns the raw platform-encoded path relative to `worktree_root`, preserving non-UTF-8 bytes.
    #[must_use]
    pub fn repo_rel_path_os(&self) -> &Path {
        &self.repo_rel_path_os
    }

    /// Returns the owning repository's object hash format.
    #[must_use]
    pub const fn hash_format(&self) -> ObjectFormat {
        self.hash_format
    }
}

#[derive(Debug)]
struct RegisteredEntry {
    info: RepoInfo,
    repo: GitCliRepo,
}

/// Tracks all Git worktrees relevant to a workspace, including subdirectory and nested layouts.
#[derive(Debug)]
pub struct RepoRegistry {
    workspace_root: PathBuf,
    next_id: u64,
    entries: BTreeMap<RepoId, RegisteredEntry>,
    by_root: BTreeMap<PathBuf, RepoId>,
}

impl RepoRegistry {
    /// Creates an empty registry rooted at `workspace_root`.
    #[must_use]
    pub fn new(workspace_root: impl AsRef<Path>) -> Self {
        Self {
            workspace_root: normalize_directory(workspace_root.as_ref()),
            next_id: 1,
            entries: BTreeMap::new(),
            by_root: BTreeMap::new(),
        }
    }

    /// Creates a registry and discovers both the enclosing repo and any nested repos below it.
    pub fn discover(workspace_root: impl AsRef<Path>) -> Result<Self, GitError> {
        let mut registry = Self::new(workspace_root);
        registry.discover_workspace()?;
        Ok(registry)
    }

    /// Returns the canonical workspace root associated with this registry.
    #[must_use]
    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// Discovers the enclosing repository (if any) and nested repositories under the workspace.
    pub fn discover_workspace(&mut self) -> Result<usize, GitError> {
        let before = self.entries.len();
        match GitCliRepo::open(&self.workspace_root) {
            Ok(repo) => {
                self.insert_repo(repo);
            }
            Err(GitError::NotRepository) => {}
            Err(error) => return Err(error),
        }
        let root = self.workspace_root.clone();
        self.scan_nested_repos(&root)?;
        Ok(self.entries.len().saturating_sub(before))
    }

    /// Opens and registers the repository containing `start_path`, deduplicating by worktree root.
    pub fn register(&mut self, start_path: impl AsRef<Path>) -> Result<RepoId, GitError> {
        let target = self.make_absolute(start_path.as_ref());
        let repo = GitCliRepo::open(&target)?;
        Ok(self.insert_repo(repo))
    }

    /// Returns metadata for all registered repositories ordered by [`RepoId`].
    #[must_use]
    pub fn repos(&self) -> Vec<&RepoInfo> {
        self.entries.values().map(|entry| &entry.info).collect()
    }

    /// Returns the number of registered repositories.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no repositories are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns topology metadata for `id`.
    #[must_use]
    pub fn info(&self, id: RepoId) -> Option<&RepoInfo> {
        self.entries.get(&id).map(|entry| &entry.info)
    }

    /// Returns the live [`GitCliRepo`] handle for `id`.
    #[must_use]
    pub fn get(&self, id: RepoId) -> Option<&GitCliRepo> {
        self.entries.get(&id).map(|entry| &entry.repo)
    }

    /// Resolves `path` to the deepest registered owning worktree without spawning Git.
    #[must_use]
    pub fn resolve_path(&self, path: impl AsRef<Path>) -> Option<RepoLocation> {
        let raw = path.as_ref();
        if has_parent_dir(raw) {
            return None;
        }
        let candidate = self.normalize_entry_path(raw)?;
        let mut best: Option<(&RegisteredEntry, PathBuf, usize)> = None;
        for entry in self.entries.values() {
            if let Ok(relative) = candidate.strip_prefix(&entry.info.worktree_root) {
                let depth = entry.info.worktree_root.components().count();
                let should_replace = best
                    .as_ref()
                    .is_none_or(|(_, _, best_depth)| depth > *best_depth);
                if should_replace {
                    best = Some((entry, relative.to_path_buf(), depth));
                }
            }
        }
        let (entry, relative, _) = best?;
        let (repo_rel_path, repo_rel_path_os) = if relative.as_os_str().is_empty() {
            (String::new(), PathBuf::new())
        } else {
            let os_rel = normalize_repo_path_os(&relative).ok()?;
            let display = os_rel.to_string_lossy().into_owned();
            (display, PathBuf::from(os_rel))
        };
        Some(RepoLocation {
            repo_id: entry.info.id,
            worktree_root: entry.info.worktree_root.clone(),
            git_dir: entry.info.git_dir.clone(),
            common_dir: entry.info.common_dir.clone(),
            repo_rel_path,
            repo_rel_path_os,
            hash_format: entry.info.hash_format,
        })
    }

    /// Discovers on demand if `path` lies inside an unregistered nested repo within the workspace.
    ///
    /// Symlink leaves and symlink directories are never followed into external repositories,
    /// and canonicalized discovery anchors must remain inside `workspace_root`.
    pub fn locate_path(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<Option<RepoLocation>, GitError> {
        let raw = path.as_ref();
        if has_parent_dir(raw) {
            return Ok(None);
        }
        let Some(candidate) = self.normalize_entry_path(raw) else {
            return Ok(None);
        };
        if let Some(dir) = existing_directory_within(&candidate, &self.workspace_root) {
            match GitCliRepo::open(dir) {
                Ok(repo) => {
                    self.insert_repo(repo);
                }
                Err(GitError::NotRepository) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(self.resolve_path(&candidate))
    }

    /// Inserts a discovered repository, reusing the existing [`RepoId`] on canonical root match.
    fn insert_repo(&mut self, repo: GitCliRepo) -> RepoId {
        let root = normalize_directory(&repo.worktree_dir);
        if let Some(existing) = self.by_root.get(&root) {
            return *existing;
        }
        let id = RepoId::new(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let info = RepoInfo {
            id,
            worktree_root: root.clone(),
            git_dir: normalize_directory(&repo.git_dir),
            common_dir: normalize_directory(&repo.common_dir),
            hash_format: repo.object_format,
            is_linked_worktree: repo.is_linked_worktree(),
        };
        self.by_root.insert(root, id);
        self.entries.insert(id, RegisteredEntry { info, repo });
        id
    }

    /// Recursively scans subdirectories for `.git` directories or worktree/submodule `.git` files.
    fn scan_nested_repos(&mut self, root: &Path) -> Result<(), GitError> {
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let read_dir = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => continue,
                Err(error) => {
                    return Err(GitError::Io {
                        operation: "scan workspace directory",
                        path: dir,
                        message: error.to_string(),
                    });
                }
            };
            if dir != self.workspace_root && dir.join(".git").symlink_metadata().is_ok() {
                match GitCliRepo::open(&dir) {
                    Ok(repo) => {
                        self.insert_repo(repo);
                    }
                    Err(GitError::NotRepository) => {}
                    Err(error) => return Err(error),
                }
            }
            for item in read_dir {
                let Ok(entry) = item else {
                    continue;
                };
                if entry.file_name() == ".git" {
                    continue;
                }
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_dir() && !file_type.is_symlink() {
                    stack.push(entry.path());
                }
            }
        }
        Ok(())
    }

    fn make_absolute(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.workspace_root.join(path)
        }
    }

    /// Normalizes a path for matching without following symlinks below `workspace_root` or at leaves.
    ///
    /// Rejects `..` on the raw input before joining with `workspace_root` so relative escapes such
    /// as `..\sibling\file` cannot collapse across a verbatim Windows workspace prefix.
    fn normalize_entry_path(&self, path: &Path) -> Option<PathBuf> {
        if has_parent_dir(path) {
            return None;
        }
        let absolute = self.make_absolute(path);
        Some(
            match classify_workspace_containment(&absolute, &self.workspace_root) {
                WorkspaceContainment::Inside(rel) => {
                    preserve_symlinks_under(&self.workspace_root, &rel)
                }
                WorkspaceContainment::Ambiguous => absolute,
                WorkspaceContainment::Outside => normalize_preserving_symlink_leaf(&absolute),
            },
        )
    }
}
