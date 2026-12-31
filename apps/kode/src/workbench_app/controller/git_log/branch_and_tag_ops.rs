// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 22 Git Log operations: inline tag creation, favorites toggle, sort order,
//! console tab visibility, branch/tag context menu, and guarded branch/tag deletion.

use std::path::PathBuf;

use kode_core::i18n::ArgValue;
use kode_git::{GitRefEntry, GitRefKind};

use super::GitLogController;
use crate::workbench_app::emit::bottom::git_log::log_models::{
    BranchDeleteConfirmState, BranchMenuAction, BranchMenuState, TagPromptState,
};
#[cfg(test)]
use crate::workbench_app::emit::bottom::git_log::log_models::GitLogSortOrder;
use crate::workbench_app::i18n::{tr, tr_args};

/// Validates a candidate Git tag name conservatively before invoking `git tag`.
pub(crate) fn validate_tag_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(tr("git-w22-tag-prompt-empty"));
    }
    let bad = trimmed.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        || trimmed.contains("..")
        || trimmed.contains('~')
        || trimmed.contains('^')
        || trimmed.contains(':')
        || trimmed.contains('?')
        || trimmed.contains('*')
        || trimmed.contains('[')
        || trimmed.contains('\\')
        || trimmed.starts_with('-')
        || trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.ends_with('.')
        || trimmed.ends_with(".lock");
    if bad {
        return Err(tr("git-w22-tag-prompt-invalid"));
    }
    Ok(trimmed.to_owned())
}

impl GitLogController {
    /// Returns the active inline tag creation prompt, if open.
    pub(crate) const fn tag_prompt(&self) -> Option<&TagPromptState> {
        self.w9.tag_prompt.as_ref()
    }

    /// Appends printable characters into the inline tag creation prompt.
    pub(crate) fn tag_prompt_push_text(&mut self, text: &str) {
        if let Some(prompt) = self.w9.tag_prompt.as_mut() {
            let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if !filtered.is_empty() {
                prompt.input.push_str(&filtered);
                prompt.error = None;
            }
        }
    }

    /// Removes the last character from the inline tag creation prompt.
    pub(crate) fn tag_prompt_pop_char(&mut self) {
        if let Some(prompt) = self.w9.tag_prompt.as_mut() {
            prompt.input.pop();
            prompt.error = None;
        }
    }

    /// Dismisses the inline tag creation prompt without creating a tag.
    pub(crate) fn cancel_tag_prompt(&mut self) {
        self.w9.tag_prompt = None;
    }

    /// Validates and dispatches `git tag <name> <oid>` against the commit's owning repository.
    pub(crate) fn confirm_tag_prompt(&mut self) -> Result<String, String> {
        let Some(mut prompt) = self.w9.tag_prompt.take() else {
            return Err(tr("git-w22-tag-prompt-empty"));
        };
        let tag_name = match validate_tag_name(&prompt.input) {
            Ok(name) => name,
            Err(err) => {
                prompt.error = Some(err.clone());
                self.w9.tag_prompt = Some(prompt);
                return Err(err);
            }
        };
        let target_root = if prompt.repo_root.as_os_str().is_empty() {
            self.current_repo_root()
        } else {
            prompt.repo_root
        };
        let args = [
            ("name", ArgValue::Str(&tag_name)),
            ("short", ArgValue::Str(&prompt.short_oid)),
        ];
        self.spawn_menu_op_in_repo(
            target_root,
            vec!["tag".to_owned(), tag_name.clone(), prompt.target_oid],
            "git-w22-tag-label",
            tr_args("git-w22-tag-done", &args),
            false,
            None,
        )?;
        Ok(tr_args("git-w22-tag-bg", &args))
    }

    /// Returns whether the left branch/tag tree shows only favorited refs.
    #[cfg(test)]
    pub(crate) const fn favorites_only(&self) -> bool {
        self.w9.favorites_only
    }

    /// Toggles the Favorites-only filter in the left branch/tag tree.
    pub(crate) fn toggle_favorites_only(&mut self) {
        self.w9.favorites_only = !self.w9.favorites_only;
    }

    /// Returns the active commit graph sort order.
    #[cfg(test)]
    pub(crate) const fn sort_order(&self) -> GitLogSortOrder {
        self.w9.sort_order
    }

    /// Toggles commit graph display order between newest-first and oldest-first.
    pub(crate) fn toggle_sort_order(&mut self) {
        self.w9.sort_order = self.w9.sort_order.toggled();
        self.graph_scroll_offset = 0;
    }

    /// Returns whether the Git Console header tab has been closed by the user.
    #[cfg(test)]
    pub(crate) const fn is_console_tab_hidden(&self) -> bool {
        self.w9.console_tab_hidden
    }

    /// Hides the Git Console header tab.
    pub(crate) fn hide_console_tab(&mut self) {
        self.w9.console_tab_hidden = true;
    }

    /// Reopens the Git Console header tab.
    pub(crate) fn show_console_tab(&mut self) {
        self.w9.console_tab_hidden = false;
    }

    /// Returns the currently selected ref index in the left Branch/Tag tree, if any.
    #[cfg(test)]
    pub(crate) const fn selected_ref_index(&self) -> Option<usize> {
        self.w9.selected_ref_index
    }

    /// Returns the active Branch/Tag context menu state, if open.
    #[cfg(test)]
    #[allow(dead_code, reason = "Used by Branch/Tag context menu tests")]
    pub(crate) const fn branch_menu(&self) -> Option<&BranchMenuState> {
        self.w9.branch_menu.as_ref()
    }

    /// Returns the active Branch/Tag deletion confirmation state, if open.
    #[cfg(test)]
    pub(crate) const fn branch_delete_confirm(&self) -> Option<&BranchDeleteConfirmState> {
        self.w9.branch_delete_confirm.as_ref()
    }

    /// Opens the right-click context menu for a branch/tag row in the left tree.
    pub(crate) fn open_branch_menu(&mut self, ref_index: usize) -> Result<(), String> {
        let Some(entry) = self.refs.get(ref_index) else {
            return Err(tr("git-w22-branch-delete-none"));
        };
        if entry.kind == GitRefKind::Head {
            return Ok(());
        }
        self.w9.selected_ref_index = Some(ref_index);
        self.w9.active_dropdown = super::filters::GitLogFilterDropdown::None;
        self.w9.commit_menu = None;
        self.w9.branch_menu = Some(BranchMenuState {
            ref_index,
            name: entry.name.clone(),
            full_ref: entry.full_ref.clone(),
            kind: entry.kind,
            is_current: entry.is_current,
            repo_root: self.ref_repo_root_for(entry),
        });
        Ok(())
    }

    /// Closes any open Branch/Tag context menu.
    pub(crate) fn close_branch_menu(&mut self) {
        self.w9.branch_menu = None;
    }

    /// Executes one typed action from the Branch/Tag right-click context menu.
    ///
    /// Returns `Ok(Some((target_oid, short_oid, repo_root)))` when requesting `New Branch from Here`
    /// so the reducer layer can open the shared Branch creation popup anchored to that sub-repo.
    pub(crate) fn execute_branch_menu_action(
        &mut self,
        action: BranchMenuAction,
    ) -> Result<Option<(String, String, PathBuf)>, String> {
        let Some(menu) = self.w9.branch_menu.take() else {
            return Ok(None);
        };
        match action {
            BranchMenuAction::Checkout => {
                let target_root = menu.repo_root;
                let args = [("name", ArgValue::Str(&menu.name))];
                let cmd_args = if menu.kind == GitRefKind::Tag {
                    vec!["switch".to_owned(), "--detach".to_owned(), menu.name.clone()]
                } else {
                    vec!["switch".to_owned(), menu.name.clone()]
                };
                self.spawn_menu_op_in_repo(
                    target_root,
                    cmd_args,
                    "git-checkout-label",
                    tr_args("git-w22-branch-checkout-done", &args),
                    false,
                    None,
                )?;
                self.async_git
                    .pending_notices
                    .push_back(tr_args("git-w22-branch-checkout-bg", &args));
                Ok(None)
            }
            BranchMenuAction::NewBranchFromHere => {
                let target_oid = self
                    .refs
                    .get(menu.ref_index)
                    .and_then(|r| r.target.as_ref().map(|oid| oid.as_str().to_owned()))
                    .unwrap_or_else(|| menu.name.clone());
                let short_oid: String = target_oid.chars().take(7).collect();
                Ok(Some((target_oid, short_oid, menu.repo_root)))
            }
            BranchMenuAction::MergeIntoCurrent => {
                let target_root = menu.repo_root;
                let args = [("name", ArgValue::Str(&menu.name))];
                self.spawn_menu_op_in_repo(
                    target_root,
                    vec!["merge".to_owned(), "--no-edit".to_owned(), menu.name.clone()],
                    "git-op-merge-name",
                    tr_args("git-w22-branch-merge-done", &args),
                    true,
                    None,
                )?;
                self.async_git
                    .pending_notices
                    .push_back(tr_args("git-w22-branch-merge-bg", &args));
                Ok(None)
            }
            BranchMenuAction::Delete => {
                self.request_delete_ref_menu(menu)?;
                Ok(None)
            }
        }
    }

    /// Requests guarded deletion of the currently selected branch or tag from the rail `Trash` icon.
    pub(crate) fn request_delete_selected_ref(&mut self) -> Result<(), String> {
        let entry = self
            .w9
            .selected_ref_index
            .and_then(|idx| self.refs.get(idx))
            .or_else(|| {
                let branch = self.paginator.filter().branch.as_deref()?;
                self.refs.iter().find(|r| r.name == branch)
            });
        let Some(entry) = entry else {
            return Err(tr("git-w22-branch-delete-none"));
        };
        if entry.kind == GitRefKind::Head || entry.is_current {
            return Err(tr_args(
                "git-w22-branch-delete-head-err",
                &[("name", ArgValue::Str(&entry.name))],
            ));
        }
        let repo_root = self.ref_repo_root_for(entry);
        self.w9.branch_delete_confirm = Some(BranchDeleteConfirmState {
            name: entry.name.clone(),
            full_ref: entry.full_ref.clone(),
            is_tag: entry.kind == GitRefKind::Tag,
            repo_root,
        });
        Ok(())
    }

    /// Cancels a pending branch/tag delete confirmation dialog.
    pub(crate) fn cancel_branch_delete(&mut self) {
        self.w9.branch_delete_confirm = None;
    }

    /// Confirms and dispatches deletion of the guarded branch or tag against its owning repo.
    pub(crate) fn confirm_branch_delete(&mut self) -> Result<String, String> {
        let Some(confirm) = self.w9.branch_delete_confirm.take() else {
            return Err(tr("git-w22-branch-delete-none"));
        };
        let target_root = if confirm.repo_root.as_os_str().is_empty() {
            self.current_repo_root()
        } else {
            confirm.repo_root
        };
        let args = [("name", ArgValue::Str(&confirm.name))];
        let (cmd_args, label, ok_notice) = if confirm.is_tag {
            (
                vec!["tag".to_owned(), "-d".to_owned(), confirm.name.clone()],
                "git-w22-tag-delete-label",
                tr_args("git-w22-tag-deleted", &args),
            )
        } else {
            (
                vec!["branch".to_owned(), "-d".to_owned(), confirm.name.clone()],
                "git-branch-delete-failed",
                tr_args("git-branch-deleted", &args),
            )
        };
        self.spawn_menu_op_in_repo(target_root, cmd_args, label, ok_notice.clone(), false, None)?;
        self.w9.selected_ref_index = None;
        Ok(ok_notice)
    }

    fn request_delete_ref_menu(&mut self, menu: BranchMenuState) -> Result<(), String> {
        if menu.is_current || menu.kind == GitRefKind::Head {
            return Err(tr_args(
                "git-w22-branch-delete-head-err",
                &[("name", ArgValue::Str(&menu.name))],
            ));
        }
        self.w9.branch_delete_confirm = Some(BranchDeleteConfirmState {
            name: menu.name,
            full_ref: menu.full_ref,
            is_tag: menu.kind == GitRefKind::Tag,
            repo_root: menu.repo_root,
        });
        Ok(())
    }

    fn ref_repo_root_for(&self, entry: &GitRefEntry) -> PathBuf {
        let _ = entry;
        self.e4
            .repo_filter_root
            .clone()
            .unwrap_or_else(|| self.current_repo_root())
    }

    /// Toggles between collapsible folder tree and flat changed-file list.
    pub(crate) fn toggle_tree_flat(&mut self) {
        self.tree_mode = !self.tree_mode;
        self.details_scroll_offset = 0;
    }

    /// Toggles collapse state for one directory path inside the changed-files tree.
    pub(crate) fn toggle_dir(&mut self, path: &str) {
        if !self.collapsed_dirs.remove(path) {
            self.collapsed_dirs.insert(path.to_owned());
        }
        let max_offset = self.current_file_nodes().len().saturating_sub(1);
        self.details_scroll_offset = self.details_scroll_offset.min(max_offset);
    }

    /// Expands all directory nodes inside the changed-files tree.
    pub(crate) fn expand_all_dirs(&mut self) {
        self.collapsed_dirs.clear();
    }

    /// Collapses every directory node inside the changed-files tree (including Virtual Row 0).
    pub(crate) fn collapse_all_dirs(&mut self) {
        let paths: Vec<String> = if self.w9.virtual_row_selected
            && let Some(row) = self.w9.virtual_uncommitted.as_ref()
        {
            row.files.iter().map(|f| f.path.clone()).collect()
        } else if let Some(details) = &self.selected_details {
            details.files.iter().map(|f| f.path.clone()).collect()
        } else {
            Vec::new()
        };
        for path in paths {
            let mut prefix = String::new();
            let parts: Vec<&str> = path.split('/').collect();
            for seg in parts.iter().take(parts.len().saturating_sub(1)) {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(seg);
                self.collapsed_dirs.insert(prefix.clone());
            }
        }
        let max_offset = self.current_file_nodes().len().saturating_sub(1);
        self.details_scroll_offset = self.details_scroll_offset.min(max_offset);
    }

    /// Clears all retained entries from the shared or local bounded console ring buffer.
    pub(crate) fn clear_console(&mut self) {
        if let Some(svc) = self.service.as_deref() {
            svc.clear_console();
        } else {
            self.console.clear();
        }
        self.async_git.console_gen = self.async_git.console_gen.wrapping_add(1);
    }

    /// Records a bounded, redacted execution entry attributed to `repo_name` in the console ring.
    pub(super) fn record_console_in_repo(
        &mut self,
        repo_name: Option<&str>,
        label: &str,
        started: std::time::Instant,
        exit_code: Option<i32>,
        stderr: &str,
    ) {
        let timestamp_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let duration_ms = started.elapsed().as_millis() as u64;
        if let Some(svc) = self.service.as_deref() {
            let _ = svc.record_console_for_repo(
                repo_name,
                timestamp_ms,
                label,
                duration_ms,
                exit_code,
                stderr,
            );
        } else {
            let name = repo_name
                .filter(|s| !s.is_empty())
                .map_or_else(|| self.repo_name.clone(), str::to_owned);
            let _ = self.console.record(timestamp_ms, name, label, duration_ms, exit_code, stderr);
        }
        self.async_git.console_gen = self.async_git.console_gen.wrapping_add(1);
    }

    /// Records a bounded, redacted execution entry in the shared or local console ring buffer.
    pub(super) fn record_console(
        &mut self,
        label: &str,
        started: std::time::Instant,
        exit_code: Option<i32>,
        stderr: &str,
    ) {
        self.record_console_in_repo(None, label, started, exit_code, stderr);
    }
}
