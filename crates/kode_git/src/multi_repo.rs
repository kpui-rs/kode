// @author kongweiguang
#![deny(unsafe_code)]

//! Linked-worktree-safe `git_dir` / `common_dir` resolution and bounded multi-repository discovery.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::git::GitError;

/// Default recursive directory depth for discovering nested workspace Git repositories.
pub const DEFAULT_REPO_SCAN_DEPTH: usize = 3;

/// Hard cap on visited directories during recursive discovery to bound I/O on huge monorepos.
const MAX_SCAN_DIRS: usize = 2_048;

const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    ".git",
    "ref",
    "dist",
    "build",
    "out",
    ".hg",
    ".svn",
    ".venv",
    "__pycache__",
    ".cache",
    ".codegraph",
];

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

/// Discovered repository metadata enriched with display labels for multi-repo routing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredRepo {
    /// Resolved working tree and Git metadata paths.
    pub dirs: ResolvedGitDirs,
    /// Short display name derived from the repository directory basename.
    pub name: String,
    /// Slash-normalized path relative to the workspace root (`"."` when workspace root itself).
    pub relative_path: String,
    /// Fast subprocess-free branch label read from `.git/HEAD`, when available.
    pub branch_hint: Option<String>,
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
    let mut seen = BTreeSet::new();
    let mut visited = 0_usize;
    let mut scan = ScanState {
        max_depth,
        visited: &mut visited,
        seen: &mut seen,
        out: &mut found,
    };
    discover_walk(workspace_root, 0, &mut scan);
    found
}

/// Discovers enclosing and nested Git repositories under `workspace_root` in stable order.
///
/// Uses bounded recursive scanning that skips heavy/generated directories (`target/`,
/// `node_modules/`, `.git/`, `ref/`, `.wt-*`, symlinks) so multi-repo workspaces such as
/// `kpui/{code/kpui,code/kode,code/kpui-docs}` resolve cleanly without spawning subprocesses.
#[must_use]
pub fn discover_workspace_repos(workspace_root: &Path, max_depth: usize) -> Vec<DiscoveredRepo> {
    let canonical_ws = canonical_or_owned(workspace_root);
    let mut raw = Vec::new();
    let mut seen = BTreeSet::new();
    if let Ok(enclosing) = resolve_git_dirs_in_ancestors(&canonical_ws)
        && seen.insert(enclosing.worktree_root.clone())
    {
        raw.push(enclosing);
    }
    let mut visited = 0_usize;
    let mut scan = ScanState {
        max_depth,
        visited: &mut visited,
        seen: &mut seen,
        out: &mut raw,
    };
    discover_walk(&canonical_ws, 0, &mut scan);

    let mut repos: Vec<DiscoveredRepo> = raw
        .into_iter()
        .map(|dirs| {
            let name = dirs
                .worktree_root
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("repo")
                .to_owned();
            let relative_path = relative_label(&canonical_ws, &dirs.worktree_root);
            let branch_hint = read_head_branch_fast(&dirs.git_dir);
            DiscoveredRepo {
                dirs,
                name,
                relative_path,
                branch_hint,
            }
        })
        .collect();
    repos.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.relative_path.cmp(&right.relative_path))
    });
    repos
}

/// Reads the current branch name directly from `<git_dir>/HEAD` without spawning Git.
#[must_use]
pub fn read_head_branch_fast(git_dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(target) = trimmed.strip_prefix("ref:") {
        let ref_name = target.trim();
        let short = ref_name.strip_prefix("refs/heads/").unwrap_or(ref_name);
        return (!short.is_empty()).then(|| short.to_owned());
    }
    Some(String::from("detached"))
}

/// Strips Windows extended-length verbatim prefixes (`\\?\`) for consistent path comparisons.
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Returns the deepest discovered repository containing `path`, matching Winc's `repo_of`.
#[must_use]
pub fn repo_owning_path<'a>(
    repos: &'a [DiscoveredRepo],
    path: &Path,
) -> Option<&'a DiscoveredRepo> {
    let candidate = strip_verbatim_prefix(&canonical_or_owned(path));
    repos
        .iter()
        .filter(|repo| {
            let repo_root = strip_verbatim_prefix(&repo.dirs.worktree_root);
            candidate.starts_with(&repo_root) || path.starts_with(&repo.dirs.worktree_root)
        })
        .max_by_key(|repo| repo.dirs.worktree_root.as_os_str().len())
}

/// Initializes a new Git repository in `dir` and returns its resolved metadata paths.
pub fn init_repository(dir: &Path) -> Result<ResolvedGitDirs, GitError> {
    let out = crate::git::command::run(
        dir,
        &crate::git::command::args(&["init"]),
        None,
        None,
        "git init",
    )?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(GitError::CommandFailed {
            command: "git init",
            status: out.status.code(),
            stderr,
        });
    }
    resolve_git_dirs(dir)
}

struct ScanState<'a> {
    max_depth: usize,
    visited: &'a mut usize,
    seen: &'a mut BTreeSet<PathBuf>,
    out: &'a mut Vec<ResolvedGitDirs>,
}

fn should_skip_dir_name(name: &str) -> bool {
    IGNORED_DIRS.contains(&name) || name.starts_with(".wt-")
}

fn discover_walk(dir: &Path, depth: usize, scan: &mut ScanState<'_>) {
    if *scan.visited >= MAX_SCAN_DIRS {
        return;
    }
    *scan.visited = scan.visited.saturating_add(1);
    if let Ok(resolved) = resolve_git_dirs(dir)
        && scan.seen.insert(resolved.worktree_root.clone())
    {
        scan.out.push(resolved);
    }
    if depth >= scan.max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() || file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if should_skip_dir_name(&name_str) {
            continue;
        }
        subdirs.push(entry.path());
    }
    subdirs.sort();
    for path in subdirs {
        discover_walk(&path, depth + 1, scan);
        if *scan.visited >= MAX_SCAN_DIRS {
            break;
        }
    }
}

fn relative_label(workspace_root: &Path, repo_root: &Path) -> String {
    if let Ok(rel) = repo_root.strip_prefix(workspace_root) {
        let text = rel.to_string_lossy().replace('\\', "/");
        if text.is_empty() {
            return String::from(".");
        }
        return text;
    }
    repo_root.to_string_lossy().replace('\\', "/")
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

#[cfg(test)]
#[path = "multi_repo/tests.rs"]
mod tests;
