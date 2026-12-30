// @author kongweiguang
#![deny(unsafe_code)]

//! Workspace-fenced CWD resolution, shell discovery, status copy, and context-menu descriptors.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use kode_core::i18n::ArgValue;
use kode_terminal::driver::TerminalTransport;
use kode_terminal::shell::{detect_available_shells, resolve_working_dir};
use kode_terminal::{TerminalSessionLifecycle, TerminalSessionSummary};

use crate::workbench_app::i18n::{tr, tr_args, tr_count};

/// One discovered interactive shell profile ready for session creation or switcher menus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShellProfile {
    pub(crate) label: String,
    pub(crate) command: String,
}

/// Result of resolving a requested spawn working directory under a `workspace_gen` fence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedSpawnCwd {
    pub(crate) workspace_gen: u64,
    pub(crate) working_dir: Option<PathBuf>,
    pub(crate) fell_back: bool,
}

/// Right-click context menu actions supported by the interactive terminal pane.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalContextAction {
    Copy,
    Paste,
    SelectAll,
    ClearScrollback,
    NewTerminal,
    CloseTerminal,
}

/// UI descriptor for one terminal context-menu item.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalContextMenuItem {
    pub(crate) action: TerminalContextAction,
    pub(crate) label: &'static str,
    pub(crate) enabled: bool,
}

/// Live terminal state flags controlling context-menu item enablement.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalMenuState {
    pub(crate) has_selection: bool,
    pub(crate) has_live_session: bool,
}

/// Resolves a spawn working directory in priority order under a `workspace_gen` fence:
/// 1. `preferred_session_cwd` (e.g. active split leaf or restarted session), if valid on disk.
/// 2. `workspace_root`, if valid on disk.
/// 3. User home directory (`USERPROFILE` / `HOME`) when `fallback_to_home` is true, else `None`.
///
/// Returns `None` when `workspace_gen != current_gen` so stale requests never spawn processes.
pub(crate) fn resolve_effective_spawn_cwd(
    preferred_session_cwd: Option<&Path>,
    workspace_root: Option<&Path>,
    workspace_gen: u64,
    current_gen: u64,
    fallback_to_home: bool,
) -> Option<ResolvedSpawnCwd> {
    if workspace_gen != current_gen {
        return None;
    }
    if let Some(dir) = resolve_working_dir(preferred_session_cwd) {
        return Some(ResolvedSpawnCwd {
            workspace_gen,
            working_dir: Some(dir),
            fell_back: false,
        });
    }
    if let Some(dir) = resolve_working_dir(workspace_root) {
        return Some(ResolvedSpawnCwd {
            workspace_gen,
            working_dir: Some(dir),
            fell_back: false,
        });
    }
    let fell_back = preferred_session_cwd.is_some() || workspace_root.is_some();
    let working_dir = fallback_to_home.then(user_home_dir).flatten();
    Some(ResolvedSpawnCwd {
        workspace_gen,
        working_dir,
        fell_back,
    })
}

/// Returns the current user's validated home directory as a safe spawn fallback.
pub(crate) fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .and_then(|dir| resolve_working_dir(Some(&dir)))
}

/// Resolves a spawn working directory only when `workspace_gen` matches the live fence.
///
/// Returns `None` for stale requests whose workspace generation no longer matches. Valid requests
/// with missing or invalid directory paths safely fall back to `working_dir: None` with
/// `fell_back: true` so the native PTY backend inherits the OS default directory.
pub(crate) fn resolve_spawn_cwd(
    workspace_root: Option<&Path>,
    workspace_gen: u64,
    current_gen: u64,
) -> Option<ResolvedSpawnCwd> {
    resolve_effective_spawn_cwd(None, workspace_root, workspace_gen, current_gen, false)
}

/// Process-wide cache of validated shell profiles so opening the dropdown never probes disk.
static CACHED_SHELL_PROFILES: OnceLock<Vec<ShellProfile>> = OnceLock::new();

/// Formats a concise, unambiguous display label for a discovered host shell executable.
fn format_shell_profile_label(raw_label: &str, command: &str) -> String {
    let base = command.rsplit(['/', '\\']).next().unwrap_or(command);
    if raw_label.eq_ignore_ascii_case("PowerShell 7")
        || base.eq_ignore_ascii_case("pwsh.exe")
        || base.eq_ignore_ascii_case("pwsh")
    {
        return "PowerShell 7 (pwsh)".to_string();
    }
    if raw_label.eq_ignore_ascii_case("Command Prompt")
        || base.eq_ignore_ascii_case("cmd.exe")
        || base.eq_ignore_ascii_case("cmd")
    {
        return "Command Prompt (cmd)".to_string();
    }
    raw_label.to_string()
}

/// Converts raw `(label, command)` pairs into normalized `ShellProfile` entries.
pub(crate) fn build_shell_profiles(raw: Vec<(String, String)>) -> Vec<ShellProfile> {
    raw.into_iter()
        .map(|(label, command)| ShellProfile {
            label: format_shell_profile_label(&label, &command),
            command,
        })
        .collect()
}

/// Returns `true` when `active_command` refers to the same shell executable as `profile_command`.
///
/// Compares the full path case-insensitively first, then falls back to executable basename (without
/// trailing arguments) so `"pwsh.exe"` or `"cmd.exe /d /q"` still matches its discovered profile.
pub(crate) fn command_matches_profile(active_command: &str, profile_command: &str) -> bool {
    let active = active_command.trim().trim_matches('"');
    let profile = profile_command.trim().trim_matches('"');
    if active.is_empty() || profile.is_empty() {
        return false;
    }
    if active.eq_ignore_ascii_case(profile) {
        return true;
    }
    let active_exe = active.split_whitespace().next().unwrap_or(active).trim_matches('"');
    if active_exe.eq_ignore_ascii_case(profile) {
        return true;
    }
    let active_base = active_exe.rsplit(['/', '\\']).next().unwrap_or(active_exe);
    let profile_base = profile.rsplit(['/', '\\']).next().unwrap_or(profile);
    active_base.eq_ignore_ascii_case(profile_base)
}

/// Lists validated interactive shell profiles discovered on the current host, cached per process.
pub(crate) fn available_shell_profiles() -> Vec<ShellProfile> {
    CACHED_SHELL_PROFILES
        .get_or_init(|| build_shell_profiles(detect_available_shells()))
        .clone()
}

/// Selects the native PTY transport variant for the active platform.
pub(crate) fn native_transport_for_command(command: &str) -> TerminalTransport {
    #[cfg(windows)]
    {
        TerminalTransport::ConPty {
            command: command.to_string(),
        }
    }
    #[cfg(not(windows))]
    {
        TerminalTransport::Helper {
            command: command.to_string(),
        }
    }
}

/// Formats localized lifecycle status copy for the terminal bottom chrome.
pub(crate) fn format_terminal_status(summaries: &[TerminalSessionSummary]) -> String {
    if summaries.is_empty() {
        return tr("terminal-status-ready");
    }
    let mut active = 0_usize;
    let mut exited = 0_usize;
    let mut last_failed: Option<String> = None;
    for summary in summaries {
        match summary.state() {
            TerminalSessionLifecycle::Starting
            | TerminalSessionLifecycle::Running
            | TerminalSessionLifecycle::Uncertain => active = active.saturating_add(1),
            TerminalSessionLifecycle::Exited { .. } => exited = exited.saturating_add(1),
            TerminalSessionLifecycle::Failed(reason) => {
                last_failed = Some(reason.clone());
            }
            _ => active = active.saturating_add(1),
        }
    }
    if active > 0 {
        return tr_count("terminal-status-active", active as i64);
    }
    if let Some(reason) = last_failed {
        return tr_args(
            "terminal-start-failed-short",
            &[("reason", ArgValue::Str(&reason))],
        );
    }
    if exited > 0 {
        return tr_count("terminal-status-exited", exited as i64);
    }
    tr("terminal-status-ready")
}

/// Builds the localized right-click context menu descriptor for the terminal pane.
#[cfg(test)]
pub(crate) fn build_context_menu_items(state: TerminalMenuState) -> Vec<TerminalContextMenuItem> {
    vec![
        TerminalContextMenuItem {
            action: TerminalContextAction::Copy,
            label: "terminal-menu-copy",
            enabled: state.has_selection,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::Paste,
            label: "terminal-menu-paste",
            enabled: state.has_live_session,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::SelectAll,
            label: "terminal-menu-select-all",
            enabled: state.has_live_session,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::ClearScrollback,
            label: "terminal-menu-clear-screen",
            enabled: state.has_live_session,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::NewTerminal,
            label: "terminal-new-tab",
            enabled: true,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::CloseTerminal,
            label: "terminal-close-tab",
            enabled: state.has_live_session,
        },
    ]
}

/// Extracts a concise tab label stem from a raw shell command or session title.
pub(crate) fn concise_shell_label(raw_title: &str) -> &str {
    let trimmed = raw_title.trim();
    if trimmed.is_empty() {
        return "shell";
    }
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let without_ext = if base.len() > 4 && base[base.len() - 4..].eq_ignore_ascii_case(".exe") {
        &base[..base.len() - 4]
    } else {
        base
    };
    if without_ext.eq_ignore_ascii_case("terminal") || without_ext.is_empty() {
        "shell"
    } else {
        without_ext
    }
}

/// Maps session lifecycle to a compact tag for idle poll change detection.
pub(crate) const fn lifecycle_tag(state: &TerminalSessionLifecycle) -> u8 {
    match state {
        TerminalSessionLifecycle::Starting => 1,
        TerminalSessionLifecycle::Running => 2,
        TerminalSessionLifecycle::Exited { .. } => 3,
        TerminalSessionLifecycle::Failed(_) => 4,
        TerminalSessionLifecycle::Uncertain => 5,
        _ => 6,
    }
}

/// Captures optional failure details for lifecycle summary change detection.
pub(crate) fn lifecycle_detail(state: &TerminalSessionLifecycle) -> Option<String> {
    match state {
        TerminalSessionLifecycle::Failed(reason) => Some(reason.clone()),
        TerminalSessionLifecycle::Exited { code } => code.map(|value| value.to_string()),
        _ => None,
    }
}
