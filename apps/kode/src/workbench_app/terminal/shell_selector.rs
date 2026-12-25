// @author kongweiguang
#![deny(unsafe_code)]

//! Workspace-fenced CWD resolution, shell discovery, status copy, and context-menu descriptors.

use std::path::{Path, PathBuf};

use kode_terminal::driver::TerminalTransport;
use kode_terminal::shell::{detect_available_shells, resolve_working_dir};
use kode_terminal::{TerminalSessionLifecycle, TerminalSessionSummary};

/// One discovered interactive shell profile ready for session creation or switcher menus.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "wired by Wave 7B Integration Owner in shell switcher menu"
    )
)]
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
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "wired by Wave 7B Integration Owner in popup menu host"
    )
)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalContextMenuItem {
    pub(crate) action: TerminalContextAction,
    pub(crate) label: &'static str,
    pub(crate) enabled: bool,
}

/// Live terminal state flags controlling context-menu item enablement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalMenuState {
    pub(crate) has_selection: bool,
    pub(crate) has_live_session: bool,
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
    if workspace_gen != current_gen {
        return None;
    }
    let resolved = resolve_working_dir(workspace_root);
    let fell_back = workspace_root.is_some() && resolved.is_none();
    Some(ResolvedSpawnCwd {
        workspace_gen,
        working_dir: resolved,
        fell_back,
    })
}

/// Lists validated interactive shell profiles discovered on the current host.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "wired by Wave 7B Integration Owner in shell switcher menu"
    )
)]
pub(crate) fn available_shell_profiles() -> Vec<ShellProfile> {
    detect_available_shells()
        .into_iter()
        .map(|(label, command)| ShellProfile { label, command })
        .collect()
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

/// Formats localized Chinese lifecycle status copy for the terminal bottom chrome.
pub(crate) fn format_terminal_status(summaries: &[TerminalSessionSummary]) -> String {
    if summaries.is_empty() {
        return "终端就绪".to_string();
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
        return format!("终端 · {active} 个活跃会话");
    }
    if let Some(reason) = last_failed {
        return format!("终端启动失败 · {reason}");
    }
    if exited > 0 {
        return format!("终端 · {exited} 个会话已退出");
    }
    "终端就绪".to_string()
}

/// Builds the localized right-click context menu descriptor for the terminal pane.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "wired by Wave 7B Integration Owner in popup menu host"
    )
)]
pub(crate) fn build_context_menu_items(state: TerminalMenuState) -> Vec<TerminalContextMenuItem> {
    vec![
        TerminalContextMenuItem {
            action: TerminalContextAction::Copy,
            label: "复制",
            enabled: state.has_selection,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::Paste,
            label: "粘贴",
            enabled: state.has_live_session,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::SelectAll,
            label: "全选",
            enabled: state.has_live_session,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::ClearScrollback,
            label: "清屏",
            enabled: state.has_live_session,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::NewTerminal,
            label: "新建终端",
            enabled: true,
        },
        TerminalContextMenuItem {
            action: TerminalContextAction::CloseTerminal,
            label: "关闭终端",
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
