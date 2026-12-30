// @author kongweiguang

//! Searchable Git ref tree loader (HEAD, local branches with ahead/behind, remotes, tags, and stashes).

use std::ffi::OsString;

use super::GitOid;
use crate::git::{GitCliRepo, GitError, GitObjectId, ObjectFormat};

/// Canonical prefix attached to stash parent-marker entries returned by [`load_refs`].
///
/// Keeping stash entries inside `GitRefEntry` with this prefix avoids breaking callers that
/// exhaustively match the four existing [`GitRefKind`] variants while letting the commit graph
/// anchor every `stash@{N}` chip onto its parent commit OID.
#[cfg(test)]
const STASH_REF_PREFIX: &str = "refs/stash";

/// Returns `true` when `entry` represents a stash marker anchored on its parent commit OID.
#[cfg(test)]
#[must_use]
fn is_stash_ref(entry: &GitRefEntry) -> bool {
    entry.full_ref == STASH_REF_PREFIX
        || entry.full_ref.starts_with("refs/stash@{")
        || entry.full_ref.starts_with("refs/stash/")
}

/// Category used to group refs in the left pane of the bottom Git Log view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitRefKind {
    Head,
    Local,
    Remote,
    Tag,
}

/// One branch, remote ref, tag, or `HEAD` entry with tracking divergence counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRefEntry {
    /// Classification inside the ref tree.
    pub kind: GitRefKind,
    /// Display name (for example `main`, `origin/main`, or `v1.0.0`).
    pub name: String,
    /// Full canonical ref name (for example `refs/heads/main`).
    pub full_ref: String,
    /// Target commit object identifier when resolvable.
    pub target: Option<GitOid>,
    /// Commits ahead of upstream (for local tracking branches).
    pub ahead: u32,
    /// Commits behind upstream (for local tracking branches).
    pub behind: u32,
    /// True when this ref represents the checked-out `HEAD`.
    pub is_current: bool,
}

/// Loads `HEAD`, local branches (with ahead/behind), remote branches, and tags.
pub fn load_refs(repo: &GitCliRepo) -> Result<Vec<GitRefEntry>, GitError> {
    let mut entries = Vec::new();
    let head_args = [
        OsString::from("rev-parse"),
        OsString::from("--abbrev-ref"),
        OsString::from("HEAD"),
    ];
    let head_branch = repo
        .run_readonly_output(&head_args, "rev-parse --abbrev-ref HEAD")
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_else(|| "HEAD".to_owned());

    let head_oid_args = [
        OsString::from("rev-parse"),
        OsString::from("--verify"),
        OsString::from("HEAD^{commit}"),
    ];
    let head_target = repo
        .run_readonly_output(&head_oid_args, "rev-parse HEAD^{commit}")
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            GitObjectId::parse(text, repo.object_format()).ok()
        });
    entries.push(GitRefEntry {
        kind: GitRefKind::Head,
        name: head_branch,
        full_ref: "HEAD".to_owned(),
        target: head_target,
        ahead: 0,
        behind: 0,
        is_current: true,
    });

    let fmt = "--format=%(refname)\t%(refname:short)\t%(objectname)\t%(HEAD)\t%(upstream:track,nobracket)";
    let args = [OsString::from("for-each-ref"), OsString::from(fmt)];
    let raw = repo.run_readonly_checked(&args, "git for-each-ref")?;
    let text = String::from_utf8_lossy(&raw);
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 5 {
            continue;
        }
        let full_ref = fields[0];
        let kind = if full_ref.starts_with("refs/heads/") {
            GitRefKind::Local
        } else if full_ref.starts_with("refs/remotes/") {
            // Skip symbolic remote HEAD refs (e.g. refs/remotes/origin/HEAD -> short name "origin").
            if full_ref.ends_with("/HEAD") {
                continue;
            }
            GitRefKind::Remote
        } else if full_ref.starts_with("refs/tags/") {
            GitRefKind::Tag
        } else {
            continue;
        };
        let target = GitObjectId::parse(fields[2].trim().to_owned(), repo.object_format()).ok();
        let (ahead, behind) = parse_track_counts(fields[4]);
        entries.push(GitRefEntry {
            kind,
            name: fields[1].to_owned(),
            full_ref: full_ref.to_owned(),
            target,
            ahead,
            behind,
            is_current: fields[3].trim() == "*",
        });
    }
    entries.extend(load_stash_parent_refs(repo));
    Ok(entries)
}

/// Loads `stash@{N}` markers anchored on each stash commit's first parent OID (`%P`).
///
/// Missing or unreadable stash reflogs degrade cleanly to an empty vector so normal ref loading
/// never fails on unborn or stash-free repositories.
fn load_stash_parent_refs(repo: &GitCliRepo) -> Vec<GitRefEntry> {
    let args = [
        OsString::from("stash"),
        OsString::from("list"),
        OsString::from("--format=%gd\t%P"),
    ];
    let Ok(output) = repo.run_readonly_output(&args, "git stash list --format=%gd\\t%P") else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_stash_parent_lines(&text, repo.object_format())
}

/// Parses `selector\tparent1 [parent2 ...]` rows into parent-anchored stash ref entries.
#[must_use]
fn parse_stash_parent_lines(text: &str, format: ObjectFormat) -> Vec<GitRefEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((selector, parents_raw)) = trimmed.split_once('\t') else {
            continue;
        };
        let label = selector.trim();
        // A Git stash commit stores HEAD at stash time as its first parent commit OID.
        let Some(first_parent) = parents_raw.split_whitespace().next() else {
            continue;
        };
        if label.is_empty() {
            continue;
        }
        let Ok(target) = GitObjectId::parse(first_parent.to_owned(), format) else {
            continue;
        };
        out.push(GitRefEntry {
            kind: GitRefKind::Tag,
            name: label.to_owned(),
            full_ref: format!("refs/{label}"),
            target: Some(target),
            ahead: 0,
            behind: 0,
            is_current: false,
        });
    }
    out
}

/// Parses Git's `ahead N, behind M` tracking indicator without failing on empty values.
fn parse_track_counts(raw: &str) -> (u32, u32) {
    let mut ahead = 0_u32;
    let mut behind = 0_u32;
    for part in raw.split(',') {
        let trimmed = part.trim();
        if let Some(value) = trimmed.strip_prefix("ahead ") {
            ahead = value.trim().parse::<u32>().unwrap_or(0);
        } else if let Some(value) = trimmed.strip_prefix("behind ") {
            behind = value.trim().parse::<u32>().unwrap_or(0);
        }
    }
    (ahead, behind)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static STASH_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn run_git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn make_temp_dir(label: &str) -> PathBuf {
        let seq = STASH_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w23-refs-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        dir
    }

    #[test]
    fn track_counts_parse_zero_single_and_diverged_forms() {
        assert_eq!(parse_track_counts(""), (0, 0));
        assert_eq!(parse_track_counts("gone"), (0, 0));
        assert_eq!(parse_track_counts("ahead 3"), (3, 0));
        assert_eq!(parse_track_counts("behind 5"), (0, 5));
        assert_eq!(parse_track_counts("ahead 2, behind 7"), (2, 7));
    }

    #[test]
    fn stash_parent_parser_anchors_on_first_parent_oid() {
        let p1 = "1111111111111111111111111111111111111111";
        let p2 = "2222222222222222222222222222222222222222";
        let p3 = "3333333333333333333333333333333333333333";
        let raw = format!("stash@{{0}}\t{p1} {p2} {p3}\nstash@{{1}}\t{p2} {p3}\nbad-line\n");
        let parsed = parse_stash_parent_lines(&raw, ObjectFormat::Sha1);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "stash@{0}");
        assert_eq!(parsed[0].full_ref, "refs/stash@{0}");
        assert_eq!(parsed[0].target.as_ref().map(GitObjectId::as_str), Some(p1));
        assert!(is_stash_ref(&parsed[0]));
        assert_eq!(parsed[1].name, "stash@{1}");
        assert_eq!(parsed[1].target.as_ref().map(GitObjectId::as_str), Some(p2));
        assert!(is_stash_ref(&parsed[1]));
    }

    #[test]
    fn load_refs_attaches_stash_marker_to_parent_commit_oid() {
        let dir = make_temp_dir("stash-parent");
        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.name", "Test"]);
        run_git(&dir, &["config", "user.email", "test@example.invalid"]);
        fs::write(dir.join("note.txt"), "base\n").unwrap_or_else(|e| panic!("write: {e}"));
        run_git(&dir, &["add", "-A"]);
        run_git(&dir, &["commit", "-m", "base commit"]);
        let parent_oid = run_git(&dir, &["rev-parse", "HEAD"]);

        fs::write(dir.join("note.txt"), "wip edit\n").unwrap_or_else(|e| panic!("write: {e}"));
        run_git(&dir, &["stash", "push", "-m", "save wip"]);

        let repo = GitCliRepo::open(&dir).unwrap_or_else(|e| panic!("open repo: {e}"));
        let refs = load_refs(&repo).unwrap_or_else(|e| panic!("load_refs: {e}"));
        let stash = refs
            .iter()
            .find(|entry| is_stash_ref(entry))
            .unwrap_or_else(|| panic!("expected stash entry in {refs:?}"));
        assert_eq!(stash.name, "stash@{0}");
        assert_eq!(
            stash.target.as_ref().map(GitObjectId::as_str),
            Some(parent_oid.as_str())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_refs_reads_real_upstream_ahead_behind_counts() {
        let root = make_temp_dir("ahead-behind");
        let bare = root.join("origin.git");
        let work = root.join("work");
        fs::create_dir_all(&bare).unwrap_or_else(|e| panic!("mkdir bare: {e}"));
        fs::create_dir_all(&work).unwrap_or_else(|e| panic!("mkdir work: {e}"));
        run_git(&bare, &["init", "--bare", "-b", "main"]);
        run_git(&work, &["init", "-b", "main"]);
        run_git(&work, &["config", "user.name", "Test"]);
        run_git(&work, &["config", "user.email", "test@example.invalid"]);
        run_git(
            &work,
            &["remote", "add", "origin", bare.to_str().unwrap_or_default()],
        );
        fs::write(work.join("f.txt"), "1\n").unwrap_or_else(|e| panic!("write: {e}"));
        run_git(&work, &["add", "-A"]);
        run_git(&work, &["commit", "-m", "c1"]);
        run_git(&work, &["push", "-u", "origin", "main"]);
        fs::write(work.join("f.txt"), "2\n").unwrap_or_else(|e| panic!("write: {e}"));
        run_git(&work, &["add", "-A"]);
        run_git(&work, &["commit", "-m", "c2"]);
        fs::write(work.join("f.txt"), "3\n").unwrap_or_else(|e| panic!("write: {e}"));
        run_git(&work, &["add", "-A"]);
        run_git(&work, &["commit", "-m", "c3"]);

        let repo = GitCliRepo::open(&work).unwrap_or_else(|e| panic!("open repo: {e}"));
        let refs = load_refs(&repo).unwrap_or_else(|e| panic!("load_refs: {e}"));
        let main = refs
            .iter()
            .find(|entry| entry.kind == GitRefKind::Local && entry.name == "main")
            .unwrap_or_else(|| panic!("missing main ref"));
        assert_eq!((main.ahead, main.behind), (2, 0));
        let _ = fs::remove_dir_all(&root);
    }
}
