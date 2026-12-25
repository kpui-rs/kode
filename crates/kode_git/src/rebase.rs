// @author kongweiguang

//! Interactive Rebase plan model, `GIT_SEQUENCE_EDITOR` batch driver, and reset backup refs.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::git::{GitCliRepo, GitError};

static TEMP_SEQ_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Allowed actions for one commit line inside an Interactive Rebase plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RebaseAction {
    /// Keep commit as-is (`p`).
    Pick,
    /// Keep commit and edit its message (`r`).
    Reword,
    /// Pause after applying commit for amending (`e`).
    Edit,
    /// Fold commit into previous commit, combining messages (`s`).
    Squash,
    /// Fold commit into previous commit, discarding message (`f`).
    Fixup,
    /// Remove commit from rewritten history (`d`).
    Drop,
}

impl RebaseAction {
    /// Ordered list displayed in the Interactive Rebase action picker.
    pub const ALL: [Self; 6] = [
        Self::Pick,
        Self::Reword,
        Self::Edit,
        Self::Squash,
        Self::Fixup,
        Self::Drop,
    ];

    /// Maps single-key dialog shortcuts (`p/r/e/s/f/d`) to actions.
    #[must_use]
    pub const fn from_key(ch: char) -> Option<Self> {
        match ch.to_ascii_lowercase() {
            'p' => Some(Self::Pick),
            'r' => Some(Self::Reword),
            'e' => Some(Self::Edit),
            's' => Some(Self::Squash),
            'f' => Some(Self::Fixup),
            'd' => Some(Self::Drop),
            _ => None,
        }
    }

    /// Returns the Git todo script keyword for this action.
    #[must_use]
    pub const fn as_keyword(self) -> &'static str {
        match self {
            Self::Pick => "pick",
            Self::Reword => "reword",
            Self::Edit => "edit",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
        }
    }

    /// Returns the localized short label for UI badges.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pick => "Pick",
            Self::Reword => "Reword",
            Self::Edit => "Edit",
            Self::Squash => "Squash",
            Self::Fixup => "Fixup",
            Self::Drop => "Drop",
        }
    }
}

/// One reorderable commit row inside `RebasePlan`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebasePlanItem {
    /// Full commit OID.
    pub oid: String,
    /// Abbreviated 7-character OID for compact display.
    pub short_oid: String,
    /// Author name shown in the dialog row.
    pub author: String,
    /// Selected rebase instruction.
    pub action: RebaseAction,
    /// Original commit subject before editing.
    pub original_subject: String,
    /// Custom message used when `action` is `Reword` or `Squash`.
    pub edited_message: Option<String>,
    /// `true` when this commit already exists on a remote tracking branch.
    pub pushed: bool,
}

/// Validation failure preventing destructive or invalid interactive rebases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebaseError {
    /// Plan contains zero commits.
    EmptyPlan,
    /// Every commit in the plan was marked `Drop`.
    AllCommitsDropped,
    /// First non-dropped commit cannot be `Squash` or `Fixup`.
    LeadingSquashOrFixup {
        /// Index of the offending item.
        index: usize,
    },
    /// Underlying Git operation failed.
    Git(GitError),
}

impl fmt::Display for RebaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPlan => f.write_str("rebase plan is empty"),
            Self::AllCommitsDropped => {
                f.write_str("cannot start rebase: all commits are marked Drop")
            }
            Self::LeadingSquashOrFixup { index } => {
                write!(
                    f,
                    "cannot squash or fixup commit at row {} without an earlier kept commit",
                    index + 1
                )
            }
            Self::Git(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for RebaseError {}

impl From<GitError> for RebaseError {
    fn from(value: GitError) -> Self {
        Self::Git(value)
    }
}

/// Complete ordered Interactive Rebase plan rooted at `base_oid`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebasePlan {
    /// Parent commit onto which `items` are replayed (or `--root`).
    pub base_oid: String,
    /// Oldest-first sequence matching Git's `rebase-todo` ordering.
    pub items: Vec<RebasePlanItem>,
}

impl RebasePlan {
    /// Validates structural integrity before invoking `git rebase -i`.
    pub fn validate(&self) -> Result<(), RebaseError> {
        if self.items.is_empty() {
            return Err(RebaseError::EmptyPlan);
        }
        let mut saw_kept = false;
        for (idx, item) in self.items.iter().enumerate() {
            match item.action {
                RebaseAction::Drop => {}
                RebaseAction::Squash | RebaseAction::Fixup if !saw_kept => {
                    return Err(RebaseError::LeadingSquashOrFixup { index: idx });
                }
                RebaseAction::Pick | RebaseAction::Reword | RebaseAction::Edit => {
                    saw_kept = true;
                }
                RebaseAction::Squash | RebaseAction::Fixup => {}
            }
        }
        if !saw_kept {
            return Err(RebaseError::AllCommitsDropped);
        }
        Ok(())
    }

    /// Counts how many items in this plan are already reachable from a remote branch.
    #[must_use]
    pub fn pushed_count(&self) -> usize {
        self.items.iter().filter(|item| item.pushed).count()
    }

    /// Updates the action for one row if `index` is in bounds.
    pub fn set_action(&mut self, index: usize, action: RebaseAction) {
        if let Some(item) = self.items.get_mut(index) {
            item.action = action;
        }
    }

    /// Moves a commit row up (`-1`) or down (`+1`), returning the new index when moved.
    pub fn move_item(&mut self, index: usize, delta: isize) -> Option<usize> {
        if index >= self.items.len() {
            return None;
        }
        let target = index.checked_add_signed(delta)?;
        if target >= self.items.len() || target == index {
            return None;
        }
        self.items.swap(index, target);
        Some(target)
    }

    /// Renders standard Git `git-rebase-todo` lines in oldest-first order.
    #[must_use]
    pub fn to_todo_script(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            let subject = item.original_subject.replace(['\r', '\n'], " ");
            out.push_str(&format!(
                "{} {} {subject}\n",
                item.action.as_keyword(),
                item.oid
            ));
        }
        out
    }

    /// Returns the combined commit message queued for sequential `Reword`/`Squash` edits.
    #[must_use]
    pub fn pending_messages(&self) -> Vec<String> {
        let mut messages = Vec::new();
        let mut idx = 0_usize;
        while idx < self.items.len() {
            let item = &self.items[idx];
            if item.action == RebaseAction::Drop {
                idx += 1;
                continue;
            }
            let mut has_squash = false;
            let mut squash_msg = None;
            let mut next = idx + 1;
            while next < self.items.len() {
                match self.items[next].action {
                    RebaseAction::Squash => {
                        has_squash = true;
                        if squash_msg.is_none() {
                            squash_msg.clone_from(&self.items[next].edited_message);
                        }
                        next += 1;
                    }
                    RebaseAction::Fixup | RebaseAction::Drop => next += 1,
                    _ => break,
                }
            }
            if item.action == RebaseAction::Reword {
                let msg = item
                    .edited_message
                    .clone()
                    .unwrap_or_else(|| item.original_subject.clone());
                messages.push(msg);
            }
            if has_squash {
                let fallback = item
                    .edited_message
                    .clone()
                    .unwrap_or_else(|| item.original_subject.clone());
                messages.push(squash_msg.unwrap_or(fallback));
            }
            idx += 1;
        }
        messages
    }
}

/// Outcome of executing an Interactive Rebase batch driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebaseOutcome {
    /// Rebase finished cleanly with zero conflicts.
    Completed,
    /// Rebase paused due to conflicts or an `Edit` action (`rebase-merge`/`rebase-apply` present).
    Paused {
        /// Diagnostic stderr output from Git, scrubbed of credentials.
        stderr: String,
    },
}

/// Detects whether a rebase is currently paused using `repo.git_dir()` (linked-worktree safe).
#[must_use]
pub fn detect_rebase_paused(repo: &GitCliRepo) -> bool {
    let git_dir = repo.git_dir();
    git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists()
}

/// Creates a recoverable reset backup ref at `refs/kode-backup/reset-<epoch_ms>`.
pub fn create_reset_backup_ref(repo: &GitCliRepo, epoch_ms: u64) -> Result<String, GitError> {
    let ref_name = format!("refs/kode-backup/reset-{epoch_ms}");
    let args = [
        OsString::from("update-ref"),
        OsString::from(&ref_name),
        OsString::from("HEAD"),
    ];
    crate::git::command::checked(
        repo.worktree_dir(),
        &args,
        None,
        None,
        "git update-ref backup",
    )?;
    Ok(ref_name)
}

/// Identifies which candidate OIDs already exist on any remote tracking branch.
#[must_use]
pub fn detect_pushed_oids(repo: &GitCliRepo, target_oids: &[String]) -> BTreeSet<String> {
    if target_oids.is_empty() {
        return BTreeSet::new();
    }
    let args = [
        OsString::from("log"),
        OsString::from("--remotes"),
        OsString::from("--pretty=format:%H"),
    ];
    let Ok(output) =
        crate::git::command::run(repo.worktree_dir(), &args, None, None, "git log --remotes")
    else {
        return BTreeSet::new();
    };
    if !output.status.success() {
        return BTreeSet::new();
    }
    let reachable: BTreeSet<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect();
    target_oids
        .iter()
        .filter(|oid| reachable.contains(*oid))
        .cloned()
        .collect()
}

/// RAII cleanup guard ensuring temporary rebase sequence/message files are always removed.
struct TempFileGuard(Vec<PathBuf>);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        for path in self.0.drain(..) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Executes a validated `RebasePlan` via a shell-free `GIT_SEQUENCE_EDITOR`/`GIT_EDITOR` pair.
///
/// `sequence_editor_cmd` and `message_editor_cmd` are caller-supplied executable commands (such as
/// `kode.exe --internal-git-seq <todo>`) avoiding any external shell or interactive terminal tool.
pub fn execute_interactive_rebase(
    repo: &GitCliRepo,
    plan: &RebasePlan,
    sequence_editor_cmd: &str,
    message_editor_cmd: &str,
) -> Result<RebaseOutcome, RebaseError> {
    plan.validate()?;
    let seq = TEMP_SEQ_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_dir = std::env::temp_dir();
    let todo_path = temp_dir.join(format!("kode-rebase-todo-{}-{seq}.txt", std::process::id()));
    let msg_path = temp_dir.join(format!("kode-rebase-msg-{}-{seq}.txt", std::process::id()));
    let _guard = TempFileGuard(vec![todo_path.clone(), msg_path.clone()]);

    std::fs::write(&todo_path, plan.to_todo_script()).map_err(|e| {
        RebaseError::Git(GitError::Io {
            operation: "write rebase todo",
            path: todo_path.clone(),
            message: e.to_string(),
        })
    })?;
    let msgs = plan.pending_messages();
    let msg_body = msgs.first().map_or("", String::as_str);
    std::fs::write(&msg_path, msg_body).map_err(|e| {
        RebaseError::Git(GitError::Io {
            operation: "write rebase message",
            path: msg_path.clone(),
            message: e.to_string(),
        })
    })?;

    let output = crate::git::command::new_git_command()
        .current_dir(repo.worktree_dir())
        .args(["rebase", "-i", &plan.base_oid])
        .env("GIT_SEQUENCE_EDITOR", sequence_editor_cmd)
        .env("GIT_EDITOR", message_editor_cmd)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .output()
        .map_err(|e| {
            RebaseError::Git(GitError::GitUnavailable {
                message: e.to_string(),
            })
        })?;
    if output.status.success() {
        return Ok(RebaseOutcome::Completed);
    }
    let stderr =
        crate::log_graph::redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim());
    if detect_rebase_paused(repo) {
        return Ok(RebaseOutcome::Paused { stderr });
    }
    Err(RebaseError::Git(GitError::CommandFailed {
        command: "git rebase -i",
        status: output.status.code(),
        stderr,
    }))
}

/// Applies a prepared todo file into Git's target sequence file (used by `--internal-git-seq`).
pub fn apply_sequence_editor_file(
    plan_todo_path: &Path,
    git_target_todo: &Path,
) -> Result<(), GitError> {
    let body = std::fs::read(plan_todo_path).map_err(|e| GitError::Io {
        operation: "read rebase todo",
        path: plan_todo_path.to_path_buf(),
        message: e.to_string(),
    })?;
    std::fs::write(git_target_todo, body).map_err(|e| GitError::Io {
        operation: "write git rebase todo",
        path: git_target_todo.to_path_buf(),
        message: e.to_string(),
    })
}

/// Formats a command string quoting a path containing spaces or Unicode safely for Git hooks.
#[must_use]
pub fn format_editor_command(helper_exe: &Path, flag: &str, payload: &Path) -> String {
    let exe = helper_exe.to_string_lossy().replace('"', "\\\"");
    let file = payload.to_string_lossy().replace('"', "\\\"");
    format!("\"{exe}\" {flag} \"{file}\"")
}
