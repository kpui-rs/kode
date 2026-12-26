// @author kongweiguang
#![deny(unsafe_code)]

//! Linked-worktree-safe `git_dir` / `common_dir` resolution and multi-repository discovery.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::git::GitError;

const IGNORED_DIRS: &[&str] = &["node_modules", "target", ".git"];

/// Separated repository metadata paths supporting both standard repos and linked worktrees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedGitDirs {
    /// Working tree root containing checked-out files.
    pub worktree_root: PathBuf,
    /// Per-worktree metadata dir (`index.lock`, `rebase-merge`, `MERGE_HEAD`, changelists).
    pub git_dir: PathBuf,
    /// Shared metadata dir (`config`, `refs`, `objects`, `kode-branch-prefs.json`).
    pub common_dir: PathBuf,
    /// `true` when `worktree_root/.git` is a `gitdir:` indirection file (linked worktree).
    pub is_linked_worktree: bool,
}

/// Resolves `git_dir` and `common_dir` for `worktree_root` without assuming `.git` is a dir.
pub fn resolve_git_dirs(worktree_root: &Path) -> Result<ResolvedGitDirs, GitError> {
    let dot_git = worktree_root.join(".git");
    let meta = fs::metadata(&dot_git).map_err(|_| GitError::NotRepository)?;
    if meta.is_dir() {
        let canonical_root = canonical_or_owned(worktree_root);
        let canonical_git = canonical_or_owned(&dot_git);
        return Ok(ResolvedGitDirs {
            worktree_root: canonical_root,
            git_dir: canonical_git.clone(),
            common_dir: canonical_git,
            is_linked_worktree: false,
        });
    }
    if meta.is_file() {
        let text = fs::read_to_string(&dot_git).map_err(|_| GitError::NotRepository)?;
        let raw_gitdir = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("gitdir:"))
            .map(str::trim)
            .ok_or(GitError::NotRepository)?;
        let git_dir_path = resolve_relative(worktree_root, Path::new(raw_gitdir));
        let common_dir = read_common_dir(&git_dir_path);
        return Ok(ResolvedGitDirs {
            worktree_root: canonical_or_owned(worktree_root),
            git_dir: canonical_or_owned(&git_dir_path),
            common_dir: canonical_or_owned(&common_dir),
            is_linked_worktree: true,
        });
    }
    Err(GitError::NotRepository)
}

/// Walks upward from `start` to resolve the enclosing Git repository or linked worktree.
pub fn resolve_git_dirs_in_ancestors(start: &Path) -> Result<ResolvedGitDirs, GitError> {
    let base = canonical_or_owned(start);
    for ancestor in base.ancestors() {
        if let Ok(resolved) = resolve_git_dirs(ancestor) {
            return Ok(resolved);
        }
    }
    Err(GitError::NotRepository)
}

/// Discovers Git repositories and linked worktrees beneath `workspace_root` up to `max_depth`.
#[must_use]
pub fn discover_repos(workspace_root: &Path, max_depth: usize) -> Vec<ResolvedGitDirs> {
    let mut found = Vec::new();
    discover_walk(workspace_root, 0, max_depth, &mut found);
    found
}

fn discover_walk(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<ResolvedGitDirs>) {
    if let Ok(resolved) = resolve_git_dirs(dir) {
        out.push(resolved);
    }
    if depth >= max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.file_type() else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if IGNORED_DIRS.contains(&name_str.as_ref()) {
            continue;
        }
        discover_walk(&path, depth + 1, max_depth, out);
    }
}

/// Tracks multiple discovered repositories grouped by shared `common_dir`.
#[derive(Clone, Debug, Default)]
pub struct MultiRepoRegistry {
    by_common_dir: BTreeMap<PathBuf, Vec<ResolvedGitDirs>>,
}

impl MultiRepoRegistry {
    /// Registers one resolved repository/worktree under its `common_dir`.
    pub fn register(&mut self, dirs: ResolvedGitDirs) {
        let list = self
            .by_common_dir
            .entry(dirs.common_dir.clone())
            .or_default();
        if !list.iter().any(|existing| existing.git_dir == dirs.git_dir) {
            list.push(dirs);
        }
    }

    /// Returns all registered worktrees sharing `common_dir`.
    #[must_use]
    pub fn worktrees_for_common_dir(&self, common_dir: &Path) -> &[ResolvedGitDirs] {
        self.by_common_dir
            .get(common_dir)
            .map_or(&[], Vec::as_slice)
    }

    /// Returns the number of unique shared repositories (`common_dir`s).
    #[must_use]
    pub fn common_repo_count(&self) -> usize {
        self.by_common_dir.len()
    }
}

fn read_common_dir(git_dir: &Path) -> PathBuf {
    let file = git_dir.join("commondir");
    if let Ok(raw) = fs::read_to_string(file) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return resolve_relative(git_dir, Path::new(trimmed));
        }
    }
    git_dir.to_path_buf()
}

fn resolve_relative(base: &Path, candidate: &Path) -> PathBuf {
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base.join(candidate)
    }
}

fn canonical_or_owned(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
