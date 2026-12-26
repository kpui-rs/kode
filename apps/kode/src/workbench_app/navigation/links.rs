// @author kongweiguang
#![cfg_attr(
    not(test),
    allow(dead_code, reason = "WP-F6 module consumed by Wave F/G navigation integration")
)]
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
