// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal clickable URL & `file:line[:col]` resolution built on `navigation::links`.

use std::ops::Range;
use std::path::{Path, PathBuf};

pub(crate) use crate::workbench_app::navigation::links::{
    ClickableLink, detect_links_in_line, link_at_byte,
};

/// Safe action produced when the user `Ctrl+Click`s a detected terminal link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ResolvedLinkAction {
    /// Open an `http://` or `https://` URL in the OS default browser.
    OpenUrl(String),
    /// Open a workspace file and jump the editor caret to 1-based `(line, col)`.
    OpenFile {
        relative_path: String,
        line: u64,
        col: u64,
    },
}

/// Returns UTF-8 byte ranges for all safe clickable links inside `line`.
#[must_use]
pub(crate) fn visible_link_ranges(line: &str) -> Vec<Range<usize>> {
    if line.is_empty() || (!line.contains(':') && !line.contains('/')) {
        return Vec::new();
    }
    detect_links_in_line(line)
        .into_iter()
        .map(|(range, _)| range)
        .collect()
}

/// Resolves a `ClickableLink` against optional terminal `cwd` and `workspace_root`.
///
/// Rejects unsafe URL schemes, control characters, and paths that escape `workspace_root`.
#[must_use]
pub(crate) fn resolve_link_action(
    link: &ClickableLink,
    cwd: Option<&Path>,
    workspace_root: Option<&Path>,
) -> Option<ResolvedLinkAction> {
    match link {
        ClickableLink::Url(url) => is_safe_launch_url(url).then(|| ResolvedLinkAction::OpenUrl(url.clone())),
        ClickableLink::FileLocation { path, line, col } => {
            let rel = resolve_workspace_relative_path(path, cwd, workspace_root)?;
            Some(ResolvedLinkAction::OpenFile {
                relative_path: rel,
                line: (*line).max(1),
                col: (*col).max(1),
            })
        }
    }
}

/// Validates that `url` is strictly `http://` or `https://` without control characters.
#[must_use]
pub(crate) fn is_safe_launch_url(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    let Some(after) = rest else {
        return false;
    };
    !after.is_empty() && !after.starts_with('/') && !after.starts_with(':')
}

/// Launches a validated `http(s)://` URL via the OS default browser without shell interpolation.
pub(crate) fn open_safe_url(url: &str) -> Result<(), String> {
    if !is_safe_launch_url(url) {
        return Err("unsafe_url_scheme".to_string());
    }
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32")
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = url;
        Err("unsupported_platform".to_string())
    }
}

/// Resolves an absolute or relative path into a forward-slash path inside `workspace_root`.
fn resolve_workspace_relative_path(
    raw: &str,
    cwd: Option<&Path>,
    workspace_root: Option<&Path>,
) -> Option<String> {
    let root = workspace_root?;
    let canon_root = std::fs::canonicalize(root).ok()?;
    let candidate = Path::new(raw);
    let probes: Vec<PathBuf> = if candidate.is_absolute() {
        vec![candidate.to_path_buf()]
    } else {
        let mut list = Vec::with_capacity(2);
        if let Some(dir) = cwd {
            list.push(dir.join(candidate));
        }
        list.push(root.join(candidate));
        list
    };
    for probe in probes {
        if !probe.is_file() {
            continue;
        }
        let Ok(canon) = std::fs::canonicalize(&probe) else {
            continue;
        };
        if let Ok(rel) = canon.strip_prefix(&canon_root) {
            return Some(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    None
}
