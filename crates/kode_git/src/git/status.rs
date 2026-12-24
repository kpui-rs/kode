// @author kongweiguang

//! Typed snapshot model for `git status --porcelain=v2 -z`.

mod parse;

use std::borrow::Cow;

use super::identity::GitObjectId;

pub(super) use parse::parse_porcelain_v2_z;

/// Controls whether ignored entries are requested from `git status --porcelain=v2 -z`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IgnoredEntries {
    /// Exclude ignored paths (default, fast for large build trees).
    #[default]
    Exclude,
    /// Include matching ignored paths (`--ignored=matching`).
    Matching,
}

/// Branch `HEAD` state reported by `# branch.head`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum GitHeadState {
    /// Symbolic branch reference name (for example `main`).
    Branch(String),
    /// Detached `HEAD` state (`(detached)`).
    Detached,
}

/// Parsed `# branch.*` metadata emitted by `git status --porcelain=v2 -z --branch`.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitBranchInfo {
    head_oid: Option<GitObjectId>,
    is_unborn: bool,
    head: Option<GitHeadState>,
    head_raw: Option<Vec<u8>>,
    upstream: Option<String>,
    upstream_raw: Option<Vec<u8>>,
    ahead: Option<u64>,
    behind: Option<u64>,
}

impl GitBranchInfo {
    /// Returns the commit OID of `HEAD`, or `None` for an unborn branch.
    #[must_use]
    pub fn head_oid(&self) -> Option<&GitObjectId> {
        self.head_oid.as_ref()
    }

    /// Returns `true` when Git reported `# branch.oid (initial)`.
    #[must_use]
    pub const fn is_unborn(&self) -> bool {
        self.is_unborn
    }

    /// Returns the current branch name or detached `HEAD` state.
    #[must_use]
    pub fn head(&self) -> Option<&GitHeadState> {
        self.head.as_ref()
    }

    /// Returns the raw branch name bytes when `HEAD` points to a symbolic branch.
    #[must_use]
    pub fn head_raw_bytes(&self) -> Option<&[u8]> {
        self.head_raw.as_deref()
    }

    /// Returns the configured upstream branch name, if any.
    #[must_use]
    pub fn upstream(&self) -> Option<&str> {
        self.upstream.as_deref()
    }

    /// Returns the raw upstream branch name bytes, preserving non-UTF-8 sequences.
    #[must_use]
    pub fn upstream_raw_bytes(&self) -> Option<&[u8]> {
        self.upstream_raw.as_deref()
    }

    /// Returns the ahead count relative to upstream, if reported.
    #[must_use]
    pub const fn ahead(&self) -> Option<u64> {
        self.ahead
    }

    /// Returns the behind count relative to upstream, if reported.
    #[must_use]
    pub const fn behind(&self) -> Option<u64> {
        self.behind
    }
}

/// Two-character `<XY>` index/worktree status code from porcelain v2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GitStatusCode {
    index: u8,
    worktree: u8,
}

impl GitStatusCode {
    /// Parses a two-byte ASCII `<XY>` status field.
    fn parse(raw: &[u8]) -> Option<Self> {
        if raw.len() != 2 || !raw[0].is_ascii() || !raw[1].is_ascii() {
            return None;
        }
        Some(Self {
            index: raw[0],
            worktree: raw[1],
        })
    }

    /// Returns the staged/index status character (`X`).
    #[must_use]
    pub const fn index(self) -> char {
        self.index as char
    }

    /// Returns the worktree status character (`Y`).
    #[must_use]
    pub const fn worktree(self) -> char {
        self.worktree as char
    }
}

/// Four-character submodule state field (`<sub>`) from porcelain v2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GitSubmoduleState([u8; 4]);

impl GitSubmoduleState {
    /// Parses a four-byte submodule state field.
    fn parse(raw: &[u8]) -> Option<Self> {
        let bytes: [u8; 4] = raw.try_into().ok()?;
        if !bytes.iter().all(u8::is_ascii) {
            return None;
        }
        Some(Self(bytes))
    }

    /// Returns `true` when the entry represents a submodule (`S...`).
    #[must_use]
    pub const fn is_submodule(self) -> bool {
        self.0[0] == b'S'
    }

    /// Returns the raw four-character ASCII state string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("N...")
    }
}

/// Ordinary (`1`) or renamed/copied (`2`) entry from porcelain v2 `-z`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitChangeEntry {
    code: GitStatusCode,
    submodule: GitSubmoduleState,
    mode_head: u32,
    mode_index: u32,
    mode_worktree: u32,
    oid_head: Option<GitObjectId>,
    oid_index: Option<GitObjectId>,
    rename_or_copy: Option<(char, u16)>,
    path: Vec<u8>,
    orig_path: Option<Vec<u8>>,
}

impl GitChangeEntry {
    /// Returns the `<XY>` status code.
    #[must_use]
    pub const fn code(&self) -> GitStatusCode {
        self.code
    }

    /// Returns the submodule status field.
    #[must_use]
    pub const fn submodule(&self) -> GitSubmoduleState {
        self.submodule
    }

    /// Returns the octal mode in `HEAD`.
    #[must_use]
    pub const fn mode_head(&self) -> u32 {
        self.mode_head
    }

    /// Returns the octal mode in the index.
    #[must_use]
    pub const fn mode_index(&self) -> u32 {
        self.mode_index
    }

    /// Returns the octal mode in the worktree.
    #[must_use]
    pub const fn mode_worktree(&self) -> u32 {
        self.mode_worktree
    }

    /// Returns the `HEAD` object ID, or `None` when absent (all-zero null OID).
    #[must_use]
    pub fn oid_head(&self) -> Option<&GitObjectId> {
        self.oid_head.as_ref()
    }

    /// Returns the index object ID, or `None` when absent (all-zero null OID).
    #[must_use]
    pub fn oid_index(&self) -> Option<&GitObjectId> {
        self.oid_index.as_ref()
    }

    /// Returns `(kind, score)` for renamed (`'R'`) or copied (`'C'`) entries.
    #[must_use]
    pub const fn rename_or_copy(&self) -> Option<(char, u16)> {
        self.rename_or_copy
    }

    /// Returns the exact raw path bytes.
    #[must_use]
    pub fn path_bytes(&self) -> &[u8] {
        &self.path
    }

    /// Returns the path as UTF-8 when valid.
    #[must_use]
    pub fn path_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.path).ok()
    }

    /// Returns the lossy UTF-8 representation of the path.
    #[must_use]
    pub fn path_lossy(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.path)
    }

    /// Returns the raw original path bytes for renamed/copied entries.
    #[must_use]
    pub fn orig_path_bytes(&self) -> Option<&[u8]> {
        self.orig_path.as_deref()
    }

    /// Returns the original path as UTF-8 when present and valid.
    #[must_use]
    pub fn orig_path_str(&self) -> Option<&str> {
        self.orig_path
            .as_deref()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
    }
}

/// Unmerged conflict entry (`u`) from porcelain v2 `-z`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitConflictEntry {
    code: GitStatusCode,
    submodule: GitSubmoduleState,
    modes: [u32; 4],
    oids: [Option<GitObjectId>; 3],
    path: Vec<u8>,
}

impl GitConflictEntry {
    /// Returns the `<XY>` conflict code (for example `UU`, `AA`, `DD`).
    #[must_use]
    pub const fn code(&self) -> GitStatusCode {
        self.code
    }

    /// Returns the submodule status field.
    #[must_use]
    pub const fn submodule(&self) -> GitSubmoduleState {
        self.submodule
    }

    /// Returns `[mode_stage1, mode_stage2, mode_stage3, mode_worktree]`.
    #[must_use]
    pub const fn modes(&self) -> [u32; 4] {
        self.modes
    }

    /// Returns `[oid_stage1, oid_stage2, oid_stage3]`, with `None` for missing sides.
    #[must_use]
    pub fn oids(&self) -> &[Option<GitObjectId>; 3] {
        &self.oids
    }

    /// Returns the exact raw conflict path bytes.
    #[must_use]
    pub fn path_bytes(&self) -> &[u8] {
        &self.path
    }

    /// Returns the conflict path as UTF-8 when valid.
    #[must_use]
    pub fn path_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.path).ok()
    }
}

/// One typed status entry decoded from `git status --porcelain=v2 -z`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitStatusEntry {
    /// Ordinary (`1`) or renamed/copied (`2`) tracked entry.
    Changed(GitChangeEntry),
    /// Unmerged conflict entry (`u`).
    Unmerged(GitConflictEntry),
    /// Untracked file entry (`?`).
    Untracked(Vec<u8>),
    /// Ignored file entry (`!`).
    Ignored(Vec<u8>),
}

impl GitStatusEntry {
    /// Returns the exact raw path bytes for this entry.
    #[must_use]
    pub fn path_bytes(&self) -> &[u8] {
        match self {
            Self::Changed(entry) => &entry.path,
            Self::Unmerged(entry) => &entry.path,
            Self::Untracked(path) | Self::Ignored(path) => path,
        }
    }

    /// Returns the entry path as UTF-8 when valid.
    #[must_use]
    pub fn path_str(&self) -> Option<&str> {
        std::str::from_utf8(self.path_bytes()).ok()
    }
}

/// Complete parsed result of `git status --porcelain=v2 -z`.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStatusSnapshot {
    branch: GitBranchInfo,
    entries: Vec<GitStatusEntry>,
}

impl GitStatusSnapshot {
    /// Returns parsed `# branch.*` header information.
    #[must_use]
    pub fn branch(&self) -> &GitBranchInfo {
        &self.branch
    }

    /// Returns all parsed status entries in Git's emitted order.
    #[must_use]
    pub fn entries(&self) -> &[GitStatusEntry] {
        &self.entries
    }

    /// Updates the parsed branch `HEAD` state after disambiguating sentinel branch names.
    pub(super) fn set_branch_head(&mut self, head: GitHeadState, raw: Option<Vec<u8>>) {
        self.branch.head = Some(head);
        self.branch.head_raw = raw;
    }
}
