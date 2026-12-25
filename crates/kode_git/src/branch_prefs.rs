// @author kongweiguang
#![deny(unsafe_code)]

//! Branch favorites/recent persistence (`<common_dir>/kode-branch-prefs.json`) and
//! contiguous-substring-first fuzzy branch scoring.

use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::GitError;

/// Maximum number of recently visited branch refs retained across sessions.
pub const RECENT_BRANCH_CAP: usize = 5;
/// Shared metadata filename persisted strictly under `<common_dir>`.
pub const BRANCH_PREFS_FILENAME: &str = "kode-branch-prefs.json";

static PREFS_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Group priority used as a deterministic tie-breaker after fuzzy score.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BranchGroup {
    Favorites = 0,
    Recent = 1,
    Local = 2,
    Remote = 3,
    Tags = 4,
}

/// Execution plan chosen when switching branches on a possibly dirty worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmartCheckoutPlan {
    Direct,
    CarryChanges,
    StashAndSwitch { stash_message: String },
    Abort,
}

/// Shared branch picker preferences stored under `<common_dir>/kode-branch-prefs.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchPrefs {
    pub favorites: BTreeSet<String>,
    pub recent: VecDeque<String>,
    pub ignore_revs: bool,
}

impl BranchPrefs {
    /// Loads preferences from `<common_dir>/kode-branch-prefs.json`, defaulting cleanly if absent.
    pub fn load_from_common_dir(common_dir: &Path) -> Result<Self, GitError> {
        let path = common_dir.join(BRANCH_PREFS_FILENAME);
        let raw = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(GitError::CommandFailed {
                    command: "branch-prefs-load",
                    status: None,
                    stderr: err.to_string(),
                });
            }
        };
        Ok(parse_prefs_json(&raw))
    }

    /// Saves preferences atomically to `<common_dir>/kode-branch-prefs.json` via sibling temp + rename.
    ///
    /// Rationale: linked worktrees have a `.git` file rather than a directory; writing under
    /// `common_dir` shares favorites across worktrees and avoids mutating `<common_dir>/config`.
    pub fn save_to_common_dir(&self, common_dir: &Path) -> Result<(), GitError> {
        let target = common_dir.join(BRANCH_PREFS_FILENAME);
        let payload = self.to_json_string();
        write_atomic_file(&target, payload.as_bytes()).map_err(|err| GitError::CommandFailed {
            command: "branch-prefs-save",
            status: None,
            stderr: err.to_string(),
        })
    }

    /// Toggles a full ref name in `favorites` and returns `true` if it is now starred.
    pub fn toggle_favorite(&mut self, full_ref: &str) -> bool {
        if self.favorites.remove(full_ref) {
            false
        } else {
            self.favorites.insert(full_ref.to_owned());
            true
        }
    }

    /// Promotes `full_ref` to the front of `recent`, enforcing `RECENT_BRANCH_CAP = 5`.
    pub fn record_recent(&mut self, full_ref: &str) {
        self.recent.retain(|entry| entry != full_ref);
        self.recent.push_front(full_ref.to_owned());
        while self.recent.len() > RECENT_BRANCH_CAP {
            let _ = self.recent.pop_back();
        }
    }

    /// Classifies a ref into `Favorites`, `Recent`, or its caller-supplied fallback group.
    #[must_use]
    pub fn classify_group(&self, full_ref: &str, base_group: BranchGroup) -> BranchGroup {
        if self.favorites.contains(full_ref) {
            BranchGroup::Favorites
        } else if self.recent.iter().any(|r| r == full_ref) {
            BranchGroup::Recent
        } else {
            base_group
        }
    }

    /// Serializes preferences as compact deterministic JSON without external crates.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        let mut out = String::from("{\"favorites\":[");
        for (idx, item) in self.favorites.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            push_json_string(&mut out, item);
        }
        out.push_str("],\"recent\":[");
        for (idx, item) in self.recent.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            push_json_string(&mut out, item);
        }
        out.push_str("],\"ignore_revs\":");
        out.push_str(if self.ignore_revs { "true" } else { "false" });
        out.push('}');
        out
    }
}

/// Scores a branch name against `query` prioritizing exact > prefix > contiguous > subsequence.
///
/// Exact: `+1000`; Prefix: `+600`; Contiguous substring: `+400` (`+120` on `/`, `-`, `_` boundary);
/// Non-contiguous subsequence: `+100 - gap * 4`.
#[must_use]
pub fn score_branch_query(candidate: &str, query: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let c = candidate.to_ascii_lowercase();
    if c == q {
        return Some(1_000);
    }
    if c.starts_with(&q) {
        return Some(600);
    }
    if let Some(byte_pos) = c.find(&q) {
        let boundary = byte_pos > 0
            && matches!(
                c.as_bytes().get(byte_pos.saturating_sub(1)),
                Some(b'/' | b'-' | b'_')
            );
        let bonus = if boundary { 120 } else { 0 };
        return Some(400 + bonus - (byte_pos as i32).min(60));
    }
    // Fall back to ordered non-contiguous subsequence matching with span-gap penalty.
    let mut c_chars = c.chars().enumerate();
    let mut first_idx = None;
    let mut last_idx = 0_usize;
    for q_ch in q.chars() {
        let found = c_chars.find(|(_, ch)| *ch == q_ch)?;
        if first_idx.is_none() {
            first_idx = Some(found.0);
        }
        last_idx = found.0;
    }
    let span = last_idx.saturating_sub(first_idx.unwrap_or(0)).saturating_add(1);
    let gaps = span.saturating_sub(q.chars().count()) as i32;
    Some(100 - gaps.saturating_mul(4))
}

/// Splits a slash-delimited branch name into `(folder_prefix, leaf)` for optional tree grouping.
#[must_use]
pub fn group_branch_prefix(name: &str) -> Option<(&str, &str)> {
    let (prefix, leaf) = name.split_once('/')?;
    if prefix.is_empty() || leaf.is_empty() {
        None
    } else {
        Some((prefix, leaf))
    }
}

/// Parses the strict subset of JSON emitted by [`BranchPrefs::to_json_string`].
fn parse_prefs_json(raw: &str) -> BranchPrefs {
    let mut prefs = BranchPrefs::default();
    if let Some(arr) = extract_json_array(raw, "favorites") {
        for item in parse_json_string_array(arr) {
            prefs.favorites.insert(item);
        }
    }
    if let Some(arr) = extract_json_array(raw, "recent") {
        for item in parse_json_string_array(arr).into_iter().take(RECENT_BRANCH_CAP) {
            prefs.recent.push_back(item);
        }
    }
    if let Some(pos) = raw.find("\"ignore_revs\"") {
        let tail = raw[pos..].trim_start();
        prefs.ignore_revs = tail.contains(":true") || tail.contains(": true");
    }
    prefs
}

fn extract_json_array<'a>(raw: &'a str, key: &str) -> Option<&'a str> {
    let pattern = format!("\"{key}\"");
    let start = raw.find(&pattern)? + pattern.len();
    let after_colon = raw[start..].split_once(':')?.1.trim_start();
    let body = after_colon.strip_prefix('[')?;
    let mut escaped = false;
    let mut in_str = false;
    for (idx, ch) in body.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
        } else if ch == '"' {
            in_str = true;
        } else if ch == ']' {
            return Some(&body[..idx]);
        }
    }
    None
}

fn parse_json_string_array(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = body.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            continue;
        }
        let mut s = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    Some('"') => s.push('"'),
                    Some('\\') => s.push('\\'),
                    Some('n') => s.push('\n'),
                    Some('r') => s.push('\r'),
                    Some('t') => s.push('\t'),
                    Some(other) => s.push(other),
                    None => break,
                },
                other => s.push(other),
            }
        }
        if !s.is_empty() {
            out.push(s);
        }
    }
    out
}

fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
}

/// Writes `bytes` atomically via a unique sibling temp file, `sync_all`, close, and rename.
pub(crate) fn write_atomic_file(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = target.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "target has no parent")
    })?;
    fs::create_dir_all(parent)?;
    let mut temp_path = None;
    let mut file = None;
    for _ in 0..32 {
        let seq = PREFS_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".kode-git-{}-{seq}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(handle) => {
                temp_path = Some(candidate);
                file = Some(handle);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let (Some(temp_path), Some(mut file)) = (temp_path, file) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to allocate temp file",
        ));
    };
    let write_res = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&temp_path, target) {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    Ok(())
}
