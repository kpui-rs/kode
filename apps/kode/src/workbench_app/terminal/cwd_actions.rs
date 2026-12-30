// @author kongweiguang
#![deny(unsafe_code)]

//! Shell-safe directory quoting and non-destructive `OpenTerminalAt` actions.

use std::path::Path;

/// Target shell syntax for safe directory escaping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellQuoteKind {
    PowerShell,
    PosixSh,
    Cmd,
}

/// Safely quotes `dir` for embedding inside a shell command without command injection.
#[cfg(test)]
#[must_use]
pub(crate) fn shell_escape_dir(dir: &Path, kind: ShellQuoteKind) -> String {
    let raw = dir.to_string_lossy();
    let dialect = match kind {
        ShellQuoteKind::PowerShell => super::shell_escape::ShellEscapeKind::PowerShell,
        ShellQuoteKind::PosixSh => super::shell_escape::ShellEscapeKind::Posix,
        ShellQuoteKind::Cmd => super::shell_escape::ShellEscapeKind::Cmd,
    };
    super::shell_escape::escape_path_for_shell(&raw, dialect)
}

/// Classifies a shell executable command into its quoting syntax.
#[must_use]
pub(crate) fn classify_shell_quote_kind(command: &str) -> ShellQuoteKind {
    let lower = command.to_ascii_lowercase();
    if lower.contains("pwsh") || lower.contains("powershell") {
        ShellQuoteKind::PowerShell
    } else if lower.contains("cmd") {
        ShellQuoteKind::Cmd
    } else {
        ShellQuoteKind::PosixSh
    }
}

impl super::TerminalSlot {
    /// Reuses an existing open session whose cwd equals `abs_dir`, or spawns a new one there.
    ///
    /// Never mutates `self.workspace_root` so subsequent default terminals keep repo root cwd.
    pub(crate) fn open_in_directory_preserving_root(
        &mut self,
        command: &str,
        abs_dir: &Path,
    ) -> Result<kode_terminal::TerminalSessionId, String> {
        let reuse_id = find_matching_cwd_session(&self.manager, &self.session_cwds, abs_dir);
        if let Some(id) = reuse_id {
            let _ = self.switch_session(id);
            return Ok(id);
        }
        let _quote = classify_shell_quote_kind(command);
        let workspace_gen = self.workspace_gen;
        self.open_in(
            super::shell_selector::native_transport_for_command(command),
            Some(abs_dir),
            workspace_gen,
        )
    }

    /// Resolves the working directory for a new, split, or restarted terminal session via one
    /// SSOT priority rule: preferred session cwd -> workspace root -> user home directory.
    ///
    /// When `prefer_session` is `None` and `workspace_root` is unset (for example under async
    /// skeleton startup before `finish_init`), falls back to the active session's known cwd so
    /// new tabs and profile launches never inherit the launcher process directory.
    pub(crate) fn effective_spawn_cwd(
        &self,
        prefer_session: Option<kode_terminal::TerminalSessionId>,
    ) -> Option<std::path::PathBuf> {
        let preferred = prefer_session
            .or_else(|| {
                self.workspace_root
                    .is_none()
                    .then(|| self.manager.active_session_id())
                    .flatten()
            })
            .and_then(|id| self.session_cwds.get(&id))
            .map(std::path::PathBuf::as_path);
        super::shell_selector::resolve_effective_spawn_cwd(
            preferred,
            self.workspace_root.as_deref(),
            self.workspace_gen,
            self.workspace_gen,
            true,
        )
        .and_then(|resolved| resolved.working_dir)
    }

    /// Captures the workspace root on first default-session open when skeleton startup left it unset.
    ///
    /// Ensures split panes, shell-profile launches, and workspace-relative `Ctrl+Click` file links
    /// all share the real workspace root without waiting for a workspace switch.
    pub(super) fn record_workspace_root_if_unset(
        &mut self,
        root: Option<&Path>,
        workspace_gen: u64,
    ) {
        if self.workspace_root.is_none()
            && workspace_gen == self.workspace_gen
            && let Some(dir) = kode_terminal::shell::resolve_working_dir(root)
        {
            self.workspace_root = Some(dir);
        }
    }

    /// Returns the recorded starting working directory for `id`.
    #[cfg(test)]
    pub(crate) fn session_cwd(&self, id: kode_terminal::TerminalSessionId) -> Option<&Path> {
        self.session_cwds.get(&id).map(std::path::PathBuf::as_path)
    }

    /// Returns the immutable global workspace root used by default terminal creation.
    #[cfg(test)]
    pub(crate) fn workspace_root(&self) -> Option<&Path> {
        self.workspace_root.as_deref()
    }
}

fn find_matching_cwd_session(
    manager: &kode_terminal::TerminalSessionManager,
    cwds: &std::collections::BTreeMap<kode_terminal::TerminalSessionId, std::path::PathBuf>,
    abs_dir: &Path,
) -> Option<kode_terminal::TerminalSessionId> {
    manager.summaries().into_iter().find_map(|summary| {
        let id = summary.id();
        (summary.is_open() && cwds.get(&id).is_some_and(|cwd| cwd == abs_dir)).then_some(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_escape_neutralizes_quotes_and_subshells() {
        let evil = Path::new("C:/work/a'b$(whoami);rm");
        assert_eq!(
            shell_escape_dir(evil, ShellQuoteKind::PowerShell),
            "'C:/work/a''b$(whoami);rm'"
        );
        assert_eq!(
            shell_escape_dir(evil, ShellQuoteKind::PosixSh),
            "'C:/work/a'\\''b$(whoami);rm'"
        );
        assert_eq!(
            shell_escape_dir(Path::new("C:/work/a\"b"), ShellQuoteKind::Cmd),
            "\"C:/work/a\"\"b\""
        );
    }

    #[test]
    fn open_in_directory_reuses_exact_cwd_and_preserves_workspace_root() {
        let mut slot = super::super::TerminalSlot::new();
        let root = std::path::PathBuf::from("C:/workspace/repo");
        let sub = std::path::PathBuf::from("C:/workspace/repo/src/foo");
        slot.set_workspace_root(Some(root.clone()), 1);
        let id = slot
            .open_in(kode_terminal::driver::TerminalTransport::LoopbackForTests, None, 1)
            .unwrap_or_else(|e| panic!("loopback open failed: {e}"));
        slot.session_cwds.insert(id, sub.clone());
        assert_eq!(find_matching_cwd_session(&slot.manager, &slot.session_cwds, &sub), Some(id));
        assert_eq!(find_matching_cwd_session(&slot.manager, &slot.session_cwds, &root), None);
        assert_eq!(slot.workspace_root(), Some(root.as_path()));
        assert_eq!(slot.session_cwd(id), Some(sub.as_path()));
    }

    #[test]
    fn split_new_and_restart_inherit_session_cwd_and_workspace_root_without_process_cwd() {
        let base = std::env::temp_dir().join(format!(
            "kode_w36_term_cwd_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let ws = base.join("ws");
        let sub = ws.join("sub");
        std::fs::create_dir_all(&sub).unwrap_or_else(|e| panic!("mkdir sub: {e}"));

        // Simulate async skeleton startup where workspace_root starts unset (None, gen 0).
        let mut slot = super::super::TerminalSlot::new();
        let first = slot
            .open_in(kode_terminal::driver::TerminalTransport::LoopbackForTests, Some(&ws), 0)
            .unwrap_or_else(|e| panic!("open first: {e}"));
        assert_eq!(slot.session_cwd(first), Some(ws.as_path()));

        // Split Right and Split Down must inherit first session's cwd even when workspace_root is None.
        let right = slot
            .split_active_with_transport(
                super::super::layout_state::SplitAxis::Vertical,
                kode_terminal::driver::TerminalTransport::LoopbackForTests,
            )
            .unwrap_or_else(|e| panic!("split right: {e}"));
        assert_eq!(slot.session_cwd(right), Some(ws.as_path()));

        let down = slot
            .split_active_with_transport(
                super::super::layout_state::SplitAxis::Horizontal,
                kode_terminal::driver::TerminalTransport::LoopbackForTests,
            )
            .unwrap_or_else(|e| panic!("split down: {e}"));
        assert_eq!(slot.session_cwd(down), Some(ws.as_path()));

        // record_workspace_root_if_unset captures the real workspace root once provided.
        slot.record_workspace_root_if_unset(Some(&ws), 0);
        assert_eq!(slot.workspace_root(), Some(ws.as_path()));

        // Restart preserves session cwd over workspace root; missing session cwd falls back to workspace root.
        slot.session_cwds.insert(right, sub.clone());
        let restarted_right = slot
            .restart_session_with_transport(
                right,
                kode_terminal::driver::TerminalTransport::LoopbackForTests,
            )
            .unwrap_or_else(|e| panic!("restart right: {e}"));
        assert_eq!(slot.session_cwd(restarted_right), Some(sub.as_path()));

        // New tab via open() uses workspace_root (not sub) once workspace_root is recorded.
        let new_tab = slot
            .open(kode_terminal::driver::TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("new tab: {e}"));
        assert_eq!(slot.session_cwd(new_tab), Some(ws.as_path()));

        // Missing cwd and missing workspace root fall back to user home dir (when present).
        let missing = base.join("does_not_exist");
        let resolved = super::super::shell_selector::resolve_effective_spawn_cwd(
            Some(&missing),
            Some(&missing),
            0,
            0,
            true,
        )
        .unwrap_or_else(|| panic!("expected resolved cwd"));
        assert!(resolved.fell_back);
        assert_eq!(resolved.working_dir, super::super::shell_selector::user_home_dir());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn split_close_restores_single_pane_and_alt_arrows_cycle_focus() {
        let mut slot = super::super::TerminalSlot::new();
        // When not split, focus_adjacent_split_pane returns false so Alt+Left/Right pass through.
        let first = slot
            .open(kode_terminal::driver::TerminalTransport::LoopbackForTests)
            .unwrap_or_else(|e| panic!("open first: {e}"));
        assert!(!slot.focus_adjacent_split_pane(true));
        assert!(!slot.focus_adjacent_split_pane(false));

        let second = slot
            .split_active_with_transport(
                super::super::layout_state::SplitAxis::Vertical,
                kode_terminal::driver::TerminalTransport::LoopbackForTests,
            )
            .unwrap_or_else(|e| panic!("split second: {e}"));
        assert_eq!(slot.active_session_raw(), Some(second.raw()));
        assert_eq!(slot.screen_view(8).split_panes.len(), 2);

        // Alt+Left moves focus to first pane; Alt+Right moves it back to second pane.
        assert!(slot.focus_adjacent_split_pane(false));
        assert_eq!(slot.active_session_raw(), Some(first.raw()));
        assert_eq!(
            slot.extras.split_tree.as_ref().map(|t| t.active_leaf),
            Some(first)
        );
        assert!(slot.focus_adjacent_split_pane(true));
        assert_eq!(slot.active_session_raw(), Some(second.raw()));

        // Closing one split pane collapses split_tree and focuses the surviving sibling.
        assert!(slot.close_session(second));
        assert!(slot.extras.split_tree.is_none());
        assert!(slot.screen_view(8).split_panes.is_empty());
        assert_eq!(slot.active_session_raw(), Some(first.raw()));
    }
}
