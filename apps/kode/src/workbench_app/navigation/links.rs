// @author kongweiguang
#![deny(unsafe_code)]

//! Clickable `Ctrl+Click` link detector backed by `kpui::types::terminal_link::scan_links`.

use std::ops::Range;

use kpui::types::terminal_link::{LinkKind, scan_links};

/// One clickable link discovered inside source text, comments, or terminal output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClickableLink {
    Url(String),
    FileLocation { path: String, line: u64, col: u64 },
}

/// Detects all non-overlapping URLs and `path:line[:col]` references inside `line`.
#[must_use]
pub(crate) fn detect_links_in_line(line: &str) -> Vec<(Range<usize>, ClickableLink)> {
    scan_links(line)
        .into_iter()
        .filter_map(|detected| {
            let slice = detected.slice(line)?;
            let range = detected.start_byte()..detected.end_byte();
            match detected.kind() {
                LinkKind::Url => Some((range, ClickableLink::Url(slice.to_owned()))),
                LinkKind::FileLineCol => {
                    let line_num = detected.line()?;
                    let col_num = detected.col().unwrap_or(1);
                    let path = strip_line_col_suffix(slice, detected.col().is_some())?;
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

/// Returns the clickable link covering `byte_offset` inside `line`, if any.
#[must_use]
pub(crate) fn link_at_byte(line: &str, byte_offset: usize) -> Option<ClickableLink> {
    detect_links_in_line(line)
        .into_iter()
        .find_map(|(range, link)| range.contains(&byte_offset).then_some(link))
}

/// Handles editor `Ctrl+Click` on URLs and `path:line[:col]` tokens without breaking multi-cursor.
///
/// Returns `true` only when a clickable link matched and was handled; otherwise returns `false`
/// so callers keep standard `Ctrl+Click` / `Alt+Click` multi-cursor toggling intact (`MS-04`).
pub(crate) fn try_open_ctrl_click_link(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    line_number: u64,
    byte_offset: u64,
) -> bool {
    let info = state.controller.try_borrow().ok().and_then(|c| {
        let (ls, _) = c.line_byte_range_for_view(line_number)?;
        let line_text = c.line_text_for_view(line_number)?;
        let ws_root = std::path::PathBuf::from(c.workspace_root_str());
        let origin = c
            .active_nav_location()
            .map(|(path, line, col)| kode_lsp::NavLocation { path, line, col });
        Some((ls, line_text, ws_root, origin))
    });
    let Some((ls, line_text, ws_root, origin)) = info else {
        return false;
    };
    let local_byte = byte_offset.saturating_sub(ls) as usize;
    let Some(link) = link_at_byte(&line_text, local_byte) else {
        return false;
    };
    use crate::workbench_app::terminal::links::{
        ResolvedLinkAction, open_safe_url, resolve_link_action,
    };
    let Some(action) = resolve_link_action(&link, None, Some(&ws_root)) else {
        return false;
    };
    match action {
        ResolvedLinkAction::OpenUrl(url) => {
            if let Err(err) = open_safe_url(&url) {
                state.shell.notice = Some(err);
            } else {
                state.shell.notice = Some(crate::workbench_app::i18n::tr_args(
                    "common-link-opened",
                    &[("target", kode_core::i18n::ArgValue::Str(&url))],
                ));
            }
            true
        }
        ResolvedLinkAction::OpenFile {
            relative_path,
            line,
            col,
        } => {
            let target = kode_lsp::NavLocation {
                path: relative_path.clone(),
                line,
                col,
            };
            if let Some(from) = origin {
                let _ = state.lsp_bridge.record_navigation_jump(from, target);
            }
            if let Ok(mut c) = state.controller.try_borrow_mut()
                && let Err(err) = c.open_file_at(&relative_path, line, col)
            {
                state.shell.notice = Some(err);
            }
            true
        }
    }
}

/// Strips trailing `:line` or `:line:col` suffix from a validated `FileLineCol` token.
fn strip_line_col_suffix(token: &str, has_col: bool) -> Option<&str> {
    let (head, _) = token.rsplit_once(':')?;
    if has_col {
        let (path, _) = head.rsplit_once(':')?;
        Some(path)
    } else {
        Some(head)
    }
}
