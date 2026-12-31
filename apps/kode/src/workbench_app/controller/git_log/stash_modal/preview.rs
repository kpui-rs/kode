// @author kongweiguang
#![deny(unsafe_code)]

//! Background worker and unified-diff parser for live Unstash modal previews.

use std::path::PathBuf;

use kode_git::{GitCliRepo, stash_diff, stash_paths};

use super::super::GitLogController;
use super::super::async_git::{AsyncGitEvent, AsyncGitPollResult, AsyncGitState};
use crate::workbench_app::emit::bottom::git_log::log_models::{
    StashDialogMode, StashPreviewFile, StashPreviewState,
};

/// Maximum changed-file rows retained in the compact modal preview.
const MAX_PREVIEW_FILES: usize = 12;
/// Maximum diff snippet lines retained for the modal preview pane.
const MAX_SNIPPET_LINES: usize = 8;
/// Maximum characters retained per diff snippet line.
const MAX_SNIPPET_LINE_CHARS: usize = 120;

/// Completed background preview payload delivered over `AsyncGitEvent::StashPreview`.
#[derive(Debug)]
pub(in crate::workbench_app::controller::git_log) struct StashPreviewPayload {
    pub(super) repo_root: PathBuf,
    pub(super) req_gen: u64,
    pub(super) selector: String,
    pub(super) preview: StashPreviewState,
}

impl GitLogController {
    /// Schedules an off-thread diff-stat preview load for the currently selected stash entry.
    pub(super) fn request_selected_stash_preview(&mut self) {
        let Some(modal) = self.w9.stash_modal.as_mut() else {
            return;
        };
        let repo_root = modal.repo_root.clone();
        let (selector, req_gen) = match &mut modal.mode {
            StashDialogMode::Push { .. } => return,
            StashDialogMode::Unstash {
                entries,
                selected_index,
                preview,
                preview_req_gen,
                ..
            } => {
                let Some(entry) = entries.get(*selected_index) else {
                    *preview_req_gen = preview_req_gen.saturating_add(1);
                    *preview = StashPreviewState::Idle;
                    return;
                };
                *preview_req_gen = preview_req_gen.saturating_add(1);
                let sel = entry.selector.clone();
                *preview = StashPreviewState::Loading {
                    selector: sel.clone(),
                };
                (sel, *preview_req_gen)
            }
        };
        let tx = self.async_git.tx.clone();
        let wake = self.async_git.wake.clone();
        self.async_git.active_jobs = self.async_git.active_jobs.saturating_add(1);
        let worker_selector = selector.clone();
        let spawn = std::thread::Builder::new()
            .name("kode-git-stash-preview".to_owned())
            .spawn(move || {
                let preview = load_stash_preview(&repo_root, &worker_selector);
                AsyncGitState::send_and_wake(
                    &tx,
                    wake.as_ref(),
                    AsyncGitEvent::StashPreview(Box::new(StashPreviewPayload {
                        repo_root,
                        req_gen,
                        selector: worker_selector,
                        preview,
                    })),
                );
            });
        if let Err(err) = spawn {
            self.async_git.active_jobs = self.async_git.active_jobs.saturating_sub(1);
            if let Some(modal) = self.w9.stash_modal.as_mut()
                && let StashDialogMode::Unstash {
                    preview,
                    preview_req_gen,
                    ..
                } = &mut modal.mode
                && *preview_req_gen == req_gen
            {
                *preview = StashPreviewState::Failed {
                    selector,
                    message: format!("failed to spawn preview worker: {err}"),
                };
            }
        }
    }

    /// Applies a completed preview payload only if it still matches the open modal selection.
    pub(in crate::workbench_app::controller::git_log) fn finish_stash_preview(
        &mut self,
        payload: StashPreviewPayload,
    ) -> AsyncGitPollResult {
        let Some(modal) = self.w9.stash_modal.as_mut() else {
            return AsyncGitPollResult::default();
        };
        if modal.repo_root != payload.repo_root {
            return AsyncGitPollResult::default();
        }
        let StashDialogMode::Unstash {
            entries,
            selected_index,
            preview,
            preview_req_gen,
            ..
        } = &mut modal.mode
        else {
            return AsyncGitPollResult::default();
        };
        // Fence against stale results from rapid selection changes or list refreshes.
        let current_matches = entries
            .get(*selected_index)
            .is_some_and(|e| e.selector == payload.selector);
        if *preview_req_gen != payload.req_gen || !current_matches {
            return AsyncGitPollResult::default();
        }
        *preview = payload.preview;
        AsyncGitPollResult {
            changed: true,
            refresh_panel: false,
        }
    }
}

fn load_stash_preview(repo_root: &std::path::Path, selector: &str) -> StashPreviewState {
    let repo = match GitCliRepo::open(repo_root) {
        Ok(repo) => repo,
        Err(err) => {
            return StashPreviewState::Failed {
                selector: selector.to_owned(),
                message: err.to_string(),
            };
        }
    };
    let diff_text = match stash_diff(&repo, selector) {
        Ok(text) => text,
        Err(err) => {
            return StashPreviewState::Failed {
                selector: selector.to_owned(),
                message: err.to_string(),
            };
        }
    };
    let fallback_paths = if diff_text.trim().is_empty() {
        stash_paths(&repo, selector).unwrap_or_default()
    } else {
        Vec::new()
    };
    parse_stash_diff_preview(selector, &diff_text, &fallback_paths)
}

/// Parses a unified diff produced by `git stash show -p --include-untracked` into compact stats.
pub(super) fn parse_stash_diff_preview(
    selector: &str,
    diff_text: &str,
    fallback_paths: &[String],
) -> StashPreviewState {
    let mut all_files: Vec<StashPreviewFile> = Vec::new();
    let mut snippet_lines: Vec<String> = Vec::new();
    let mut current: Option<StashPreviewFile> = None;
    let mut in_hunk = false;

    for line in diff_text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(file) = current.take() {
                all_files.push(file);
            }
            current = Some(new_preview_file(parse_diff_git_path(rest)));
            in_hunk = false;
            continue;
        }
        if let Some(file) = current.as_mut() {
            process_diff_line(file, &mut in_hunk, &mut snippet_lines, line);
        }
    }
    if let Some(file) = current.take() {
        all_files.push(file);
    }
    if all_files.is_empty() && !fallback_paths.is_empty() {
        all_files.extend(fallback_paths.iter().cloned().map(new_preview_file));
    }

    let total_added = all_files.iter().map(|f| f.added).sum();
    let total_deleted = all_files.iter().map(|f| f.deleted).sum();
    let truncated_files = all_files.len().saturating_sub(MAX_PREVIEW_FILES);
    all_files.truncate(MAX_PREVIEW_FILES);
    StashPreviewState::Loaded {
        selector: selector.to_owned(),
        files: all_files,
        total_added,
        total_deleted,
        snippet_lines,
        truncated_files,
    }
}

fn new_preview_file(path: String) -> StashPreviewFile {
    StashPreviewFile {
        path,
        added: 0,
        deleted: 0,
        is_binary: false,
        is_new: false,
        is_deleted: false,
    }
}

fn process_diff_line(
    file: &mut StashPreviewFile,
    in_hunk: &mut bool,
    snippet_lines: &mut Vec<String>,
    line: &str,
) {
    if !*in_hunk {
        if line.starts_with("new file mode ") {
            file.is_new = true;
        } else if line.starts_with("deleted file mode ") {
            file.is_deleted = true;
        } else if let Some(b_path) = line.strip_prefix("+++ b/") {
            file.path = unquote_git_path(b_path);
        } else if let Some(a_path) = line.strip_prefix("--- a/")
            && file.is_deleted
        {
            file.path = unquote_git_path(a_path);
        } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
            file.is_binary = true;
        } else if line.starts_with("@@ ") {
            *in_hunk = true;
            push_snippet(snippet_lines, line);
        }
        return;
    }
    if line.starts_with("@@ ") || line.starts_with(' ') {
        push_snippet(snippet_lines, line);
    } else if line.starts_with('+') {
        file.added = file.added.saturating_add(1);
        push_snippet(snippet_lines, line);
    } else if line.starts_with('-') {
        file.deleted = file.deleted.saturating_add(1);
        push_snippet(snippet_lines, line);
    }
}

fn push_snippet(out: &mut Vec<String>, line: &str) {
    if out.len() >= MAX_SNIPPET_LINES {
        return;
    }
    let truncated = if line.chars().count() > MAX_SNIPPET_LINE_CHARS {
        let head: String = line.chars().take(MAX_SNIPPET_LINE_CHARS - 1).collect();
        format!("{head}\u{2026}")
    } else {
        line.to_owned()
    };
    out.push(truncated);
}

fn parse_diff_git_path(rest: &str) -> String {
    if let Some(idx) = rest.rfind(" b/") {
        return unquote_git_path(&rest[idx + 3..]);
    }
    unquote_git_path(rest.trim_start_matches("a/"))
}

fn unquote_git_path(raw: &str) -> String {
    raw.trim()
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .map(str::to_owned)
        .unwrap_or_else(|| raw.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_stash_diff_preview_counts_add_del_binary_and_new_files() {
        let diff = "\
diff --git a/src/app.rs b/src/app.rs
index 1111111..2222222 100644
--- a/src/app.rs
+++ b/src/app.rs
@@ -1,3 +1,4 @@
 fn main() {
-    old();
+    new_one();
+    new_two();
 }
diff --git a/new_note.txt b/new_note.txt
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/new_note.txt
@@ -0,0 +1 @@
+hello stash
diff --git a/assets/icon.png b/assets/icon.png
new file mode 100644
Binary files /dev/null and b/assets/icon.png differ
";
        let state = parse_stash_diff_preview("stash@{0}", diff, &[]);
        match state {
            StashPreviewState::Loaded {
                selector,
                files,
                total_added,
                total_deleted,
                snippet_lines,
                truncated_files,
            } => {
                assert_eq!(selector, "stash@{0}");
                assert_eq!(files.len(), 3);
                assert_eq!(truncated_files, 0);
                assert_eq!(total_added, 3);
                assert_eq!(total_deleted, 1);
                assert_eq!(files[0].path, "src/app.rs");
                assert_eq!((files[0].added, files[0].deleted), (2, 1));
                assert!(files[1].is_new);
                assert_eq!(files[1].path, "new_note.txt");
                assert_eq!((files[1].added, files[1].deleted), (1, 0));
                assert!(files[2].is_binary);
                assert_eq!(files[2].path, "assets/icon.png");
                assert!(!snippet_lines.is_empty());
                assert!(snippet_lines.iter().any(|l| l.starts_with("+    new_one()")));
            }
            other => panic!("expected Loaded preview, got {other:?}"),
        }
    }

    #[test]
    fn parse_stash_diff_preview_falls_back_to_paths_when_diff_is_empty() {
        let state = parse_stash_diff_preview("stash@{1}", "", &["empty_file.txt".to_owned()]);
        match state {
            StashPreviewState::Loaded {
                selector, files, ..
            } => {
                assert_eq!(selector, "stash@{1}");
                assert_eq!(files.len(), 1);
                assert_eq!(files[0].path, "empty_file.txt");
            }
            other => panic!("expected Loaded preview, got {other:?}"),
        }
    }
}
