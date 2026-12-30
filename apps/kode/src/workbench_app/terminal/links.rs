// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal clickable URL & `file:line[:col]` resolution backed by `kode_terminal::links`.

use std::ops::Range;
use std::path::{Path, PathBuf};

#[cfg(test)]
use kode_terminal::detect_terminal_links;
use kode_terminal::{TerminalLinkKind, TerminalSessionId, terminal_link_at_byte};

pub(crate) use crate::workbench_app::navigation::links::ClickableLink;

/// Transient terminal link span highlighted with an underline while `Ctrl` is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HoveredTerminalLink {
    pub(crate) session_id: TerminalSessionId,
    pub(crate) abs_row: usize,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
}

/// Detects all non-overlapping safe URLs and file locations in one terminal line.
#[cfg(test)]
#[must_use]
pub(crate) fn detect_links_in_line(line: &str) -> Vec<(Range<usize>, ClickableLink)> {
    detect_terminal_links(line)
        .into_iter()
        .filter_map(|detected| {
            let range = detected.start_byte()..detected.end_byte();
            match detected.kind() {
                TerminalLinkKind::Url => {
                    let slice = detected.slice(line)?;
                    Some((range, ClickableLink::Url(slice.to_owned())))
                }
                TerminalLinkKind::FileLocation => {
                    let path = detected.path(line)?;
                    let line_num = detected.line()?;
                    let col_num = detected.col().unwrap_or(1);
                    Some((
                        range,
                        ClickableLink::FileLocation {
                            path: path.to_owned(),
                            line: line_num,
                            col: col_num,
                        },
                    ))
                }
            }
        })
        .collect()
}

/// Returns the clickable terminal link covering `byte_offset` inside `line`, if any.
#[must_use]
pub(crate) fn link_at_byte(line: &str, byte_offset: usize) -> Option<ClickableLink> {
    let (link, _) = link_and_range_at_byte(line, byte_offset)?;
    Some(link)
}

/// Returns the clickable terminal link and its exact UTF-8 byte range covering `byte_offset`.
#[must_use]
pub(crate) fn link_and_range_at_byte(
    line: &str,
    byte_offset: usize,
) -> Option<(ClickableLink, Range<usize>)> {
    let detected = terminal_link_at_byte(line, byte_offset)?;
    let range = detected.start_byte()..detected.end_byte();
    let link = match detected.kind() {
        TerminalLinkKind::Url => ClickableLink::Url(detected.slice(line)?.to_owned()),
        TerminalLinkKind::FileLocation => ClickableLink::FileLocation {
            path: detected.path(line)?.to_owned(),
            line: detected.line()?,
            col: detected.col().unwrap_or(1),
        },
    };
    Some((link, range))
}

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
