// @author kongweiguang

//! Commit metadata loader, 5-block diffstat bars, and collapsible changed-file tree builder.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;

use super::GitOid;
use crate::git::{GitCliRepo, GitError, GitObjectId};

/// One visual cell in the 5-block diffstat indicator beside each changed file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiffstatBlock {
    Added,
    Deleted,
    Empty,
}

/// One changed file reported for a commit with line deltas and 5-block diffstat bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitChangedFile {
    /// Repository-relative slash-normalized path.
    pub path: String,
    /// Original repository-relative path for rename (`R`) and copy (`C`) records.
    pub old_path: Option<String>,
    /// Single-letter Git status badge (`A`, `M`, `D`, `R`, `C`).
    pub status: String,
    /// Added lines reported by `--numstat`.
    pub added: u64,
    /// Deleted lines reported by `--numstat`.
    pub removed: u64,
    /// True for binary files reported as `-\t-` by `--numstat`.
    pub binary: bool,
    /// Proportional 5-block diffstat visualization.
    pub bars: [DiffstatBlock; 5],
}

/// One visible node in the changed-files tree (directory or file) supporting tree/flat toggles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitFileTreeNode {
    /// Full slash-normalized directory or file path.
    pub path: String,
    /// Short display name for this row.
    pub label: String,
    /// Nesting depth (`0` for root-level entries).
    pub depth: usize,
    /// True when this node represents a collapsible directory.
    pub is_dir: bool,
    /// True when this directory is currently collapsed.
    pub collapsed: bool,
    /// Status badge for files (`""` for directories).
    pub status: String,
    /// True for binary files reported as `-\t-` by `--numstat`.
    pub binary: bool,
    /// Aggregated added line count.
    pub added: u64,
    /// Aggregated deleted line count.
    pub removed: u64,
    /// Aggregated 5-block diffstat bar.
    pub bars: [DiffstatBlock; 5],
}

/// Full metadata and changed-file diffstat payload for one selected commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitDetails {
    /// Full commit object ID.
    pub oid: GitOid,
    /// Short 7-character hash.
    pub short_oid: String,
    /// Subject line.
    pub subject: String,
    /// Full commit body message.
    pub body: String,
    /// Author name.
    pub author: String,
    /// Author email.
    pub author_email: String,
    /// Author date string.
    pub author_date: String,
    /// Committer name.
    pub committer: String,
    /// Committer date string.
    pub committer_date: String,
    /// Full parent commit OIDs (merge commits expose multiple selectable parents).
    pub parents: Vec<GitOid>,
    /// Index into `parents` currently used for comparison (`0` by default).
    pub selected_parent_index: usize,
    /// Branch names containing this commit.
    pub containing_branches: Vec<String>,
    /// Changed files relative to the selected parent.
    pub files: Vec<CommitChangedFile>,
}

/// Computes a 5-block proportional diffstat bar from `+added -removed` line counts.
#[must_use]
pub fn compute_diffstat_bars(added: u64, removed: u64) -> [DiffstatBlock; 5] {
    let total = added.saturating_add(removed);
    if total == 0 {
        return [DiffstatBlock::Empty; 5];
    }
    let filled = ((total.min(5)) as usize).max(usize::from(total > 0));
    let mut added_blocks = ((added as f64 / total as f64) * filled as f64).round() as usize;
    if added > 0 && added_blocks == 0 {
        added_blocks = 1;
    }
    let mut removed_blocks = filled.saturating_sub(added_blocks);
    if removed > 0 && removed_blocks == 0 && filled >= 2 {
        added_blocks = added_blocks.saturating_sub(1);
        removed_blocks = 1;
    }
    let mut bars = [DiffstatBlock::Empty; 5];
    for slot in bars.iter_mut().take(added_blocks.min(5)) {
        *slot = DiffstatBlock::Added;
    }
    for slot in bars
        .iter_mut()
        .skip(added_blocks.min(5))
        .take(removed_blocks.min(5 - added_blocks.min(5)))
    {
        *slot = DiffstatBlock::Deleted;
    }
    bars
}

/// Builds a flattened list of changed files for the flat view toggle.
#[must_use]
pub fn flatten_commit_files(files: &[CommitChangedFile]) -> Vec<CommitFileTreeNode> {
    files
        .iter()
        .map(|file| CommitFileTreeNode {
            path: file.path.clone(),
            label: file.path.clone(),
            depth: 0,
            is_dir: false,
            collapsed: false,
            status: file.status.clone(),
            binary: file.binary,
            added: file.added,
            removed: file.removed,
            bars: file.bars,
        })
        .collect()
}

#[derive(Default)]
struct DirAccumulator {
    added: u64,
    removed: u64,
    dirs: BTreeMap<String, String>,
    files: Vec<usize>,
}

/// Builds a collapsible directory tree with aggregated `+N -M` and 5-block diffstat bars.
#[must_use]
pub fn build_commit_file_tree(
    files: &[CommitChangedFile],
    collapsed_dirs: &BTreeSet<String>,
) -> Vec<CommitFileTreeNode> {
    let mut dirs: BTreeMap<String, DirAccumulator> = BTreeMap::new();
    dirs.insert(String::new(), DirAccumulator::default());

    for (file_idx, file) in files.iter().enumerate() {
        let segments: Vec<&str> = file.path.split('/').filter(|s| !s.is_empty()).collect();
        let mut parent = String::new();
        if let Some(root) = dirs.get_mut(&parent) {
            root.added = root.added.saturating_add(file.added);
            root.removed = root.removed.saturating_add(file.removed);
        }
        for seg in segments.iter().take(segments.len().saturating_sub(1)) {
            let full = if parent.is_empty() {
                (*seg).to_owned()
            } else {
                format!("{parent}/{seg}")
            };
            dirs.entry(parent.clone())
                .or_default()
                .dirs
                .insert((*seg).to_owned(), full.clone());
            let entry = dirs.entry(full.clone()).or_default();
            entry.added = entry.added.saturating_add(file.added);
            entry.removed = entry.removed.saturating_add(file.removed);
            parent = full;
        }
        dirs.entry(parent).or_default().files.push(file_idx);
    }

    let mut out = Vec::new();
    emit_file_tree_dir("", 0, &dirs, files, collapsed_dirs, &mut out);
    out
}

fn emit_file_tree_dir(
    dir_key: &str,
    depth: usize,
    dirs: &BTreeMap<String, DirAccumulator>,
    files: &[CommitChangedFile],
    collapsed_dirs: &BTreeSet<String>,
    out: &mut Vec<CommitFileTreeNode>,
) {
    let Some(node) = dirs.get(dir_key) else {
        return;
    };
    for (name, full_path) in &node.dirs {
        // Compact single-child intermediate directory chains (0 files, 1 subdir) unless collapsed.
        let mut curr_path = full_path.clone();
        let mut label = name.clone();
        while !collapsed_dirs.contains(&curr_path) {
            let Some(curr) = dirs.get(&curr_path) else {
                break;
            };
            if !curr.files.is_empty() || curr.dirs.len() != 1 {
                break;
            }
            let Some((next_name, next_path)) = curr.dirs.iter().next() else {
                break;
            };
            label.push('/');
            label.push_str(next_name);
            curr_path = next_path.clone();
        }
        let child = dirs.get(&curr_path);
        let added = child.map_or(0, |d| d.added);
        let removed = child.map_or(0, |d| d.removed);
        let collapsed = collapsed_dirs.contains(&curr_path);
        out.push(CommitFileTreeNode {
            path: curr_path.clone(),
            label,
            depth,
            is_dir: true,
            collapsed,
            status: String::new(),
            binary: false,
            added,
            removed,
            bars: compute_diffstat_bars(added, removed),
        });
        if !collapsed {
            emit_file_tree_dir(&curr_path, depth + 1, dirs, files, collapsed_dirs, out);
        }
    }
    for &idx in &node.files {
        if let Some(file) = files.get(idx) {
            let label = file
                .path
                .rsplit_once('/')
                .map_or(file.path.as_str(), |(_, name)| name)
                .to_owned();
            out.push(CommitFileTreeNode {
                path: file.path.clone(),
                label,
                depth,
                is_dir: false,
                collapsed: false,
                status: file.status.clone(),
                binary: file.binary,
                added: file.added,
                removed: file.removed,
                bars: file.bars,
            });
        }
    }
}

/// Loads full metadata, containing branches, and changed-file diffstat for one commit.
pub fn load_commit_details(
    repo: &GitCliRepo,
    oid: &GitOid,
    selected_parent_index: usize,
) -> Result<CommitDetails, GitError> {
    let fmt = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%ai%x1f%cn%x1f%ci%x1f%s%x1f%b";
    let show_args = [
        OsString::from("show"),
        OsString::from("--no-patch"),
        OsString::from(fmt),
        OsString::from(oid.as_str()),
    ];
    let raw = repo.run_readonly_checked(&show_args, "git show --no-patch")?;
    let text = String::from_utf8_lossy(&raw);
    let fields: Vec<&str> = text.trim_end_matches(['\r', '\n']).split('\x1f').collect();
    if fields.len() < 9 {
        return Err(GitError::InvalidGitOutput {
            command: "git show --no-patch",
        });
    }
    let parsed_oid = GitObjectId::parse(fields[0].trim().to_owned(), repo.object_format())?;
    let parents = fields[1]
        .split_whitespace()
        .filter(|part| !part.is_empty())
        .map(|part| GitObjectId::parse(part.to_owned(), repo.object_format()))
        .collect::<Result<Vec<_>, _>>()?;
    let chosen_index = if parents.is_empty() {
        0
    } else {
        selected_parent_index.min(parents.len() - 1)
    };
    let chosen_parent = parents.get(chosen_index);
    let files = load_changed_files(repo, &parsed_oid, chosen_parent)?;
    let containing_branches = load_containing_branches(repo, &parsed_oid);
    let short_oid = parsed_oid.as_str().chars().take(7).collect();
    Ok(CommitDetails {
        oid: parsed_oid,
        short_oid,
        subject: fields[7].to_owned(),
        body: fields[8].trim().to_owned(),
        author: fields[2].to_owned(),
        author_email: fields[3].to_owned(),
        author_date: fields[4].to_owned(),
        committer: fields[5].to_owned(),
        committer_date: fields[6].to_owned(),
        parents,
        selected_parent_index: chosen_index,
        containing_branches,
        files,
    })
}

fn load_changed_files(
    repo: &GitCliRepo,
    commit: &GitOid,
    parent: Option<&GitOid>,
) -> Result<Vec<CommitChangedFile>, GitError> {
    let mut numstat_args = vec![
        OsString::from("-c"),
        OsString::from("core.quotepath=false"),
        OsString::from("diff-tree"),
        OsString::from("--no-commit-id"),
    ];
    let mut status_args = vec![
        OsString::from("-c"),
        OsString::from("core.quotepath=false"),
        OsString::from("diff-tree"),
        OsString::from("--no-commit-id"),
    ];
    if parent.is_none() {
        numstat_args.push(OsString::from("--root"));
        status_args.push(OsString::from("--root"));
    }
    numstat_args.extend([
        OsString::from("-r"),
        OsString::from("-M"),
        OsString::from("--numstat"),
        OsString::from("-z"),
    ]);
    status_args.extend([
        OsString::from("-r"),
        OsString::from("-M"),
        OsString::from("--name-status"),
        OsString::from("-z"),
    ]);
    if let Some(p) = parent {
        numstat_args.push(OsString::from(p.as_str()));
        status_args.push(OsString::from(p.as_str()));
    }
    numstat_args.push(OsString::from(commit.as_str()));
    status_args.push(OsString::from(commit.as_str()));

    let status_raw = repo.run_readonly_checked(&status_args, "git diff-tree --name-status")?;
    let status_map = parse_status_map_z(&status_raw);
    let numstat_raw = repo.run_readonly_checked(&numstat_args, "git diff-tree --numstat")?;
    Ok(parse_numstat_z(&numstat_raw, &status_map))
}

/// Parses NUL-delimited `git diff-tree --numstat -z` records including rename/copy pairs.
fn parse_numstat_z(
    raw: &[u8],
    status_map: &BTreeMap<String, (String, Option<String>)>,
) -> Vec<CommitChangedFile> {
    let mut files = Vec::new();
    let mut records = raw.split(|&byte| byte == 0);
    while let Some(header) = records.next() {
        if header.is_empty() {
            continue;
        }
        let header_text = String::from_utf8_lossy(header);
        let mut parts = header_text.splitn(3, '\t');
        let (Some(add_raw), Some(del_raw), Some(path_raw)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (parsed_old_path, path) = if path_raw.is_empty() {
            // Rename/copy entries emit `<add>\t<del>\t\0<old_path>\0<new_path>\0` under `-z`.
            let Some(old_path_bytes) = records.next() else {
                continue;
            };
            let Some(new_path_bytes) = records.next() else {
                continue;
            };
            let old_text = String::from_utf8_lossy(old_path_bytes).into_owned();
            let new_text = String::from_utf8_lossy(new_path_bytes).into_owned();
            let old_opt = if old_text.is_empty() || old_text == new_text {
                None
            } else {
                Some(old_text)
            };
            (old_opt, new_text)
        } else {
            (None, path_raw.to_owned())
        };
        let binary = add_raw == "-" || del_raw == "-";
        let added = add_raw.parse::<u64>().unwrap_or(0);
        let removed = del_raw.parse::<u64>().unwrap_or(0);
        let (status, status_old_path) = match status_map.get(&path) {
            Some((code, old)) => (code.clone(), old.clone()),
            None => ("M".to_owned(), None),
        };
        let old_path = parsed_old_path.or(status_old_path);
        files.push(CommitChangedFile {
            path,
            old_path,
            status,
            added,
            removed,
            binary,
            bars: compute_diffstat_bars(added, removed),
        });
    }
    files
}

/// Parses NUL-delimited `git diff-tree --name-status -z` records including rename/copy pairs.
fn parse_status_map_z(raw: &[u8]) -> BTreeMap<String, (String, Option<String>)> {
    let mut map = BTreeMap::new();
    let mut records = raw.split(|&byte| byte == 0);
    while let Some(status_bytes) = records.next() {
        if status_bytes.is_empty() {
            continue;
        }
        let status_text = String::from_utf8_lossy(status_bytes);
        let code = status_text.chars().next().unwrap_or('M');
        let (old_path, path_bytes) = if matches!(code, 'R' | 'C') {
            let old_bytes = records.next();
            let new_bytes = records.next();
            let old_opt = old_bytes
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .filter(|s| !s.is_empty());
            (old_opt, new_bytes)
        } else {
            (None, records.next())
        };
        let Some(bytes) = path_bytes else {
            break;
        };
        let path = String::from_utf8_lossy(bytes).into_owned();
        let old_filtered = old_path.filter(|old| old != &path);
        map.insert(path, (code.to_string(), old_filtered));
    }
    map
}

fn load_containing_branches(repo: &GitCliRepo, oid: &GitOid) -> Vec<String> {
    let args = [
        OsString::from("branch"),
        OsString::from("--all"),
        OsString::from("--contains"),
        OsString::from(oid.as_str()),
        OsString::from("--format=%(refname:short)"),
    ];
    repo.run_readonly_output(&args, "git branch --all --contains")
        .ok()
        .filter(|out| out.status.success())
        .map(|out| parse_containing_branches(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default()
}

/// Normalizes `git branch --all --contains` output by removing symbolic HEAD/backup refs and deduplicating.
fn parse_containing_branches(stdout: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed == "HEAD"
            || trimmed.ends_with("/HEAD")
            || trimmed.starts_with("(HEAD detached")
            || trimmed.contains("refs/kode-backup/")
            || trimmed.contains("refs/kode-backups/")
        {
            continue;
        }
        let owned = trimmed.to_owned();
        if seen.insert(owned.clone()) {
            out.push(owned);
        }
    }
    out
}

#[cfg(test)]
mod tests;
