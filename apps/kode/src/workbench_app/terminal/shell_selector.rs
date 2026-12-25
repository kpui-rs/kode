// @author kongweiguang
#![deny(unsafe_code)]

//! Workspace-fenced CWD resolution, shell discovery, status copy, and context-menu descriptors.

use std::path::{Path, PathBuf};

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

impl TerminalContextMenuItem {
    /// Resolves the localized label for this descriptor using its Fluent `.ftl` key.
    #[allow(dead_code, reason = "Consumed by popup menu host once wired")]
    pub(crate) fn localized_label(&self) -> String {
        tr(self.label)
    }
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
