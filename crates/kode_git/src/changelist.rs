// @author kongweiguang
#![deny(unsafe_code)]

//! Linked-worktree-safe `ChangelistStore` persisted atomically at `<git_dir>/kode-changelists.json`.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// File name stored inside the per-worktree `git_dir` (never hardcoded under `.git/`).
pub const CHANGELISTS_FILE_NAME: &str = "kode-changelists.json";
/// Stable identifier of the built-in default changelist.
pub const DEFAULT_CHANGELIST_ID: &str = "default";

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(1);

/// Dual staging view modes offered by the Commit tool window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommitPanelMode {
    /// IDEA default: Conflicts / Changes / custom Changelists / Untracked.
    #[default]
    Changelist,
    /// Git index view: Conflicts / Staged / Changes.
    Staging,
}

/// Named group of workspace-relative paths persisted inside `ChangelistStore`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changelist {
    pub id: String,
    pub name: String,
    pub comment: String,
    pub is_active: bool,
    pub is_default: bool,
    pub paths: BTreeSet<String>,
}

/// Manages IDEA-style changelists atomically under a worktree's resolved `git_dir`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangelistStore {
    mode: CommitPanelMode,
    lists: Vec<Changelist>,
    next_seq: u64,
}

impl Default for ChangelistStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ChangelistStore {
    /// Creates a store seeded with the built-in active `"Changes"` changelist.
    #[must_use]
    pub fn new() -> Self {
        Self {
            mode: CommitPanelMode::Changelist,
            lists: vec![Changelist {
                id: DEFAULT_CHANGELIST_ID.to_owned(),
                name: "Changes".to_owned(),
                comment: String::new(),
                is_active: true,
                is_default: true,
                paths: BTreeSet::new(),
            }],
            next_seq: 1,
        }
    }

    /// Loads `<git_dir>/kode-changelists.json`, falling back safely to defaults if missing/corrupt.
    #[must_use]
    pub fn load_or_default(git_dir: &Path) -> Self {
        let path = git_dir.join(CHANGELISTS_FILE_NAME);
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::new();
        };
        Self::from_json_str(&raw).unwrap_or_else(|_| Self::new())
    }

    /// Atomically persists the store to `<git_dir>/kode-changelists.json`.
    pub fn save_atomic(&self, git_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(git_dir)
            .map_err(|e| format!("create git_dir failed for changelists: {e}"))?;
        let target = git_dir.join(CHANGELISTS_FILE_NAME);
        let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let tmp = git_dir.join(format!(
            "{CHANGELISTS_FILE_NAME}.{}.{seq}.tmp",
            std::process::id()
        ));
        let payload = self.to_json_string();
        let write_res = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(payload.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("write changelists temp failed: {err}"));
        }
        if let Err(err) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("publish changelists failed: {err}"));
        }
        Ok(())
    }

    /// Returns the active commit panel mode.
    #[must_use]
    pub const fn mode(&self) -> CommitPanelMode {
        self.mode
    }

    /// Updates the commit panel mode without mutating changelist membership.
    pub fn set_mode(&mut self, mode: CommitPanelMode) {
        self.mode = mode;
    }

    /// Returns all changelists in display order.
    #[must_use]
    pub fn lists(&self) -> &[Changelist] {
        &self.lists
    }

    /// Returns the currently active changelist ID.
    #[must_use]
    pub fn active_id(&self) -> &str {
        self.lists
            .iter()
            .find(|list| list.is_active)
            .map_or(DEFAULT_CHANGELIST_ID, |list| list.id.as_str())
    }

    /// Creates a new named changelist shell and returns its stable ID.
    pub fn create(&mut self, name: impl Into<String>, set_active: bool) -> String {
        let id = format!("cl-{}", self.next_seq);
        self.next_seq = self.next_seq.saturating_add(1);
        if set_active {
            for list in &mut self.lists {
                list.is_active = false;
            }
        }
        self.lists.push(Changelist {
            id: id.clone(),
            name: name.into(),
            comment: String::new(),
            is_active: set_active,
            is_default: false,
            paths: BTreeSet::new(),
        });
        id
    }

    /// Renames an existing changelist.
    pub fn rename(&mut self, id: &str, name: impl Into<String>) -> bool {
        let Some(list) = self.lists.iter_mut().find(|l| l.id == id) else {
            return false;
        };
        list.name = name.into();
        true
    }

    /// Deletes a non-default changelist, migrating its paths back to the default changelist.
    pub fn delete(&mut self, id: &str) -> bool {
        let Some(idx) = self.lists.iter().position(|l| l.id == id && !l.is_default) else {
            return false;
        };
        let removed = self.lists.remove(idx);
        if let Some(default) = self.lists.iter_mut().find(|l| l.is_default) {
            default.paths.extend(removed.paths);
            if removed.is_active {
                default.is_active = true;
            }
        }
        true
    }

    /// Marks the specified changelist as active.
    pub fn set_active(&mut self, id: &str) -> bool {
        if !self.lists.iter().any(|l| l.id == id) {
            return false;
        }
        for list in &mut self.lists {
            list.is_active = list.id == id;
        }
        true
    }

    /// Moves a path into `target_id`, ensuring every path belongs to at most one changelist.
    pub fn move_path(&mut self, path: &str, target_id: &str) -> bool {
        if !self.lists.iter().any(|l| l.id == target_id) {
            return false;
        }
        for list in &mut self.lists {
            if list.id == target_id {
                list.paths.insert(path.to_owned());
            } else {
                list.paths.remove(path);
            }
        }
        true
    }

    /// Removes clean/committed paths while keeping empty user changelist shells intact.
    pub fn prune_clean_paths(&mut self, dirty_paths: &BTreeSet<String>) {
        for list in &mut self.lists {
            list.paths.retain(|path| dirty_paths.contains(path));
        }
    }

    /// Serializes this store to deterministic JSON without external crates.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        let mode = match self.mode {
            CommitPanelMode::Changelist => "changelist",
            CommitPanelMode::Staging => "staging",
        };
        let mut out = format!(
            "{{\"mode\":\"{mode}\",\"next_seq\":{},\"lists\":[",
            self.next_seq
        );
        for (idx, l) in self.lists.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            push_json_str(&mut out, &l.id);
            out.push_str(",\"name\":");
            push_json_str(&mut out, &l.name);
            out.push_str(",\"comment\":");
            push_json_str(&mut out, &l.comment);
            out.push_str(&format!(
                ",\"is_active\":{},\"is_default\":{},\"paths\":[",
                l.is_active, l.is_default
            ));
            for (p_idx, p) in l.paths.iter().enumerate() {
                if p_idx > 0 {
                    out.push(',');
                }
                push_json_str(&mut out, p);
            }
            out.push_str("]}");
        }
        out.push_str("]}");
        out
    }

    /// Parses a JSON payload previously produced by `to_json_string`.
    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let mode = if extract_json_str(raw, "mode").as_deref() == Some("staging") {
            CommitPanelMode::Staging
        } else {
            CommitPanelMode::Changelist
        };
        let next_seq = extract_json_u64(raw, "next_seq").unwrap_or(1).max(1);
        let mut lists = Vec::new();
        let Some(lists_start) = raw.find("\"lists\":[") else {
            return Err("changelist JSON missing lists array".to_owned());
        };
        let mut rest = &raw[lists_start + 9..];
        while let Some(obj_start) = rest.find('{') {
            if rest[..obj_start].contains(']') {
                break;
            }
            let obj_body = &rest[obj_start..];
            let Some(obj_end) = find_matching_brace(obj_body) else {
                break;
            };
            let chunk = &obj_body[..=obj_end];
            if let Some(id) = extract_json_str(chunk, "id") {
                let name = extract_json_str(chunk, "name").unwrap_or_else(|| "Changes".to_owned());
                let comment = extract_json_str(chunk, "comment").unwrap_or_default();
                let is_active = extract_json_bool(chunk, "is_active").unwrap_or(false);
                let is_default =
                    extract_json_bool(chunk, "is_default").unwrap_or(id == DEFAULT_CHANGELIST_ID);
                let paths = extract_json_str_array(chunk, "paths")
                    .into_iter()
                    .collect::<BTreeSet<String>>();
                lists.push(Changelist {
                    id,
                    name,
                    comment,
                    is_active,
                    is_default,
                    paths,
                });
            }
            rest = &obj_body[obj_end + 1..];
        }
        if lists.is_empty() {
            return Ok(Self::new());
        }
        if !lists.iter().any(|l| l.is_active) {
            lists[0].is_active = true;
        }
        Ok(Self {
            mode,
            lists,
            next_seq,
        })
    }
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn find_matching_brace(s: &str) -> Option<usize> {
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for (idx, b) in s.bytes().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_json_str_at(s: &str) -> Option<(String, usize)> {
    let mut chars = s.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some((idx, ch)) = chars.next() {
        if ch == '\\' {
            let (_, escaped) = chars.next()?;
            match escaped {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else if ch == '"' {
            return Some((out, idx + 1));
        } else {
            out.push(ch);
        }
    }
    None
}

fn after_key<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\":");
    let pos = s.find(&pat)?;
    Some(s[pos + pat.len()..].trim_start())
}

fn extract_json_str(s: &str, key: &str) -> Option<String> {
    parse_json_str_at(after_key(s, key)?).map(|(v, _)| v)
}

fn extract_json_u64(s: &str, key: &str) -> Option<u64> {
    let tail = after_key(s, key)?;
    let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn extract_json_bool(s: &str, key: &str) -> Option<bool> {
    let tail = after_key(s, key)?;
    if tail.starts_with("true") {
        Some(true)
    } else if tail.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn extract_json_str_array(s: &str, key: &str) -> Vec<String> {
    let Some(tail) = after_key(s, key) else {
        return Vec::new();
    };
    let Some(mut rest) = tail.strip_prefix('[') else {
        return Vec::new();
    };
    let mut out = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.starts_with(']') || rest.is_empty() {
            break;
        }
        let Some((val, consumed)) = parse_json_str_at(rest) else {
            break;
        };
        out.push(val);
        rest = rest[consumed..].trim_start();
        rest = rest.strip_prefix(',').unwrap_or(rest);
    }
    out
}
