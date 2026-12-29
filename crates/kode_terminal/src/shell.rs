// @author kongweiguang

//! Portable working-directory resolution and host shell discovery.

use std::path::{Path, PathBuf};

/// Validates an optional working directory and falls back to `None` when missing or invalid.
///
/// Returning `None` lets native PTY backends inherit the operating-system default directory
/// instead of failing session creation when a persisted workspace folder has been removed.
#[must_use]
pub fn resolve_working_dir(dir: Option<&Path>) -> Option<PathBuf> {
    let candidate = dir?;
    if candidate.as_os_str().is_empty() || !candidate.is_dir() {
        return None;
    }
    Some(strip_verbatim_prefix(candidate))
}

/// Strips Windows extended-length (`\\?\`) prefixes so ConPTY shells display clean prompts.
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(raw) = path.to_str() {
            if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{unc}"));
            }
            if let Some(drive) = raw.strip_prefix(r"\\?\") {
                return PathBuf::from(drive);
            }
        }
    }
    path.to_path_buf()
}

/// Discovers available interactive shells on the current host as `(display_label, command_path)` pairs.
///
/// Entries are ordered by preference, deduplicated, and verified against the filesystem without
/// relying on hardcoded user-specific directories.
#[must_use]
pub fn detect_available_shells() -> Vec<(String, String)> {
    #[cfg(windows)]
    {
        detect_windows_shells()
    }
    #[cfg(unix)]
    {
        detect_unix_shells()
    }
    #[cfg(not(any(windows, unix)))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn detect_windows_shells() -> Vec<(String, String)> {
    use std::collections::HashSet;
    use std::env;

    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut push_if_file = |label: &str, path: PathBuf| {
        if !path.is_file() {
            return;
        }
        let Some(text) = path.to_str() else {
            return;
        };
        let key = text.to_ascii_lowercase();
        if seen.insert(key) {
            found.push((label.to_owned(), text.to_owned()));
        }
    };

    if let Some(path) = find_on_path("pwsh.exe") {
        push_if_file("PowerShell 7", path);
    }
    for var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = env::var_os(var) {
            push_if_file(
                "PowerShell 7",
                PathBuf::from(root)
                    .join("PowerShell")
                    .join("7")
                    .join("pwsh.exe"),
            );
        }
    }

    if let Some(path) = find_on_path("powershell.exe") {
        push_if_file("Windows PowerShell", path);
    }
    if let Some(root) = env::var_os("SystemRoot").or_else(|| env::var_os("WINDIR")) {
        push_if_file(
            "Windows PowerShell",
            PathBuf::from(&root)
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe"),
        );
    }

    if let Some(comspec) = env::var_os("ComSpec") {
        push_if_file("Command Prompt", PathBuf::from(comspec));
    }
    if let Some(path) = find_on_path("cmd.exe") {
        push_if_file("Command Prompt", path);
    }
    if let Some(root) = env::var_os("SystemRoot").or_else(|| env::var_os("WINDIR")) {
        push_if_file(
            "Command Prompt",
            PathBuf::from(root).join("System32").join("cmd.exe"),
        );
    }

    for var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = env::var_os(var) {
            push_if_file(
                "Git Bash",
                PathBuf::from(root).join("Git").join("bin").join("bash.exe"),
            );
        }
    }
    if let Some(git_path) = find_on_path("git.exe")
        && let Some(install_root) = git_path.parent().and_then(Path::parent)
    {
        push_if_file("Git Bash", install_root.join("bin").join("bash.exe"));
    }

    if let Some(path) = find_on_path("wsl.exe") {
        push_if_file("WSL", path);
    }
    if let Some(root) = env::var_os("SystemRoot").or_else(|| env::var_os("WINDIR")) {
        push_if_file("WSL", PathBuf::from(&root).join("System32").join("wsl.exe"));
    }

    found
}

#[cfg(windows)]
fn find_on_path(executable: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(executable);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn detect_unix_shells() -> Vec<(String, String)> {
    use std::collections::HashSet;
    use std::os::unix::fs::PermissionsExt;

    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut push_if_exec = |label: Option<&str>, path: PathBuf| {
        if !path.is_file() {
            return;
        }
        let Ok(metadata) = std::fs::metadata(&path) else {
            return;
        };
        if metadata.permissions().mode() & 0o111 == 0 {
            return;
        }
        let Some(text) = path.to_str() else {
            return;
        };
        if seen.insert(text.to_owned()) {
            let display = label.map_or_else(|| unix_shell_label(&path), str::to_owned);
            found.push((display, text.to_owned()));
        }
    };

    if let Some(default_shell) = std::env::var_os("SHELL")
        && !default_shell.is_empty()
    {
        push_if_exec(None, PathBuf::from(default_shell));
    }
    for (label, candidate) in [
        ("Zsh", "/bin/zsh"),
        ("Bash", "/bin/bash"),
        ("POSIX sh", "/bin/sh"),
    ] {
        push_if_exec(Some(label), PathBuf::from(candidate));
    }

    found
}

#[cfg(unix)]
fn unix_shell_label(path: &Path) -> String {
    match path.file_name().and_then(|name| name.to_str()) {
        Some("zsh") => "Zsh".to_owned(),
        Some("bash") => "Bash".to_owned(),
        Some("fish") => "Fish".to_owned(),
        Some("sh") => "POSIX sh".to_owned(),
        Some(other) => other.to_owned(),
        None => "Shell".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("{prefix}_{}_{nanos}", std::process::id()))
    }

    #[test]
    fn resolve_working_dir_validates_existing_directory_and_falls_back() {
        let dir = unique_temp_dir("kode_term_resolve_cwd");
        fs::create_dir_all(&dir).expect("create temp directory");
        let file = dir.join("not_a_dir.txt");
        fs::write(&file, b"ok").expect("create temp file");
        let missing = dir.join("missing_child");

        assert_eq!(resolve_working_dir(None), None);
        assert_eq!(resolve_working_dir(Some(Path::new(""))), None);
        assert_eq!(resolve_working_dir(Some(&dir)), Some(dir.clone()));
        assert_eq!(resolve_working_dir(Some(&missing)), None);
        #[cfg(windows)]
        {
            assert_eq!(
                strip_verbatim_prefix(Path::new(r"\\?\C:\kong\project")),
                PathBuf::from(r"C:\kong\project")
            );
            assert_eq!(
                strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\repo")),
                PathBuf::from(r"\\server\share\repo")
            );
        }
        assert_eq!(resolve_working_dir(Some(&file)), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_available_shells_returns_validated_entries() {
        let shells = detect_available_shells();
        assert!(!shells.is_empty(), "expected at least one host shell");
        let mut seen = std::collections::HashSet::new();
        for (label, path) in &shells {
            assert!(!label.is_empty(), "shell label must be non-empty");
            assert!(
                Path::new(path).is_file(),
                "detected shell path must exist as a file: {path}"
            );
            assert!(
                seen.insert(path.to_ascii_lowercase()),
                "detected shell path must be deduplicated: {path}"
            );
        }
        #[cfg(windows)]
        {
            let wsl_exists = std::env::var_os("SystemRoot")
                .or_else(|| std::env::var_os("WINDIR"))
                .is_some_and(|root| PathBuf::from(root).join("System32").join("wsl.exe").is_file());
            if wsl_exists {
                assert!(
                    shells.iter().any(|(label, _)| label == "WSL"),
                    "expected WSL entry when System32\\wsl.exe exists: {shells:?}"
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn spawn_conpty_in_uses_requested_working_directory() {
        use crate::{TERM_ATTR_WIDE_SPACER, TerminalSession};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let dir = unique_temp_dir("kode_term_conpty_cwd");
        fs::create_dir_all(&dir).expect("create temp directory");
        let expected = dir.to_string_lossy().to_ascii_lowercase();

        let session = TerminalSession::spawn_conpty_in(
            "cmd.exe /d /k",
            160,
            24,
            Some(dir.clone()),
            Arc::new(|| {}),
        )
        .expect("spawn ConPTY in temp directory");
        session.feed_bytes(b"cd\r\n").expect("send cd command");

        let mut collected = String::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(delta) = session.wait_for_delta(Duration::from_millis(100)) {
                for slot in 0..delta.dirty_rows().len() {
                    if let Some(cells) = delta.dirty_row_cells(slot) {
                        for cell in cells {
                            if cell.attr_flags & TERM_ATTR_WIDE_SPACER != 0 {
                                continue;
                            }
                            if cell.scalar_or_cluster_id & 0x8000_0000 == 0
                                && let Some(ch) = char::from_u32(cell.scalar_or_cluster_id)
                            {
                                collected.push(ch);
                            }
                        }
                        collected.push('\n');
                    }
                }
                if collected.to_ascii_lowercase().contains(&expected) {
                    break;
                }
            }
        }

        let _ = session.shutdown();
        let _ = fs::remove_dir_all(&dir);
        assert!(
            collected.to_ascii_lowercase().contains(&expected),
            "expected ConPTY output to contain {expected}, got:\n{collected}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn spawn_conpty_preserves_utf8_cjk_input_and_output() {
        use crate::{TERM_ATTR_WIDE_SPACER, TerminalSession};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let shells = detect_available_shells();
        let command = shells
            .iter()
            .find(|(label, _)| label == "PowerShell 7")
            .map(|(_, path)| path.as_str())
            .unwrap_or("cmd.exe /d /k");
        let session = TerminalSession::spawn_conpty_in(command, 160, 24, None, Arc::new(|| {}))
            .unwrap_or_else(|e| panic!("spawn ConPTY failed: {e}"));
        let marker = "W10_OK_中文你好";
        let payload = format!("echo {marker}\r\n");
        session
            .feed_bytes(payload.as_bytes())
            .unwrap_or_else(|e| panic!("feed UTF-8 CJK failed: {e}"));

        let mut collected = String::new();
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            if let Some(delta) = session.wait_for_delta(Duration::from_millis(100)) {
                for slot in 0..delta.dirty_rows().len() {
                    if let Some(cells) = delta.dirty_row_cells(slot) {
                        for cell in cells {
                            if cell.attr_flags & TERM_ATTR_WIDE_SPACER != 0 {
                                continue;
                            }
                            if cell.scalar_or_cluster_id & 0x8000_0000 == 0
                                && let Some(ch) = char::from_u32(cell.scalar_or_cluster_id)
                            {
                                collected.push(ch);
                            }
                        }
                        collected.push('\n');
                    }
                }
                if collected.contains(marker) {
                    break;
                }
            }
        }

        let _ = session.shutdown();
        assert!(
            collected.contains(marker),
            "expected ConPTY output to contain {marker}, got:\n{collected}"
        );
    }
}
