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
}
