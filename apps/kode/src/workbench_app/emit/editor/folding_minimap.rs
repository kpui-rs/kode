// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded code-folding range projection and indent guide helpers.
//!
//! Fold structure is owned by `kode_editor::FoldingMap` per view (see A3); this module only
//! projects the already-computed ranges into 1-based emission ranges for `WorkbenchView`
//! consumers. It never scans source text for folds.

mod indent_guides;

#[cfg(test)]
pub(crate) use self::indent_guides::compute_indent_guides;
pub(crate) use self::indent_guides::IndentGuide;

/// One foldable document range expressed in 1-based inclusive document lines.
///
/// `collapsed` reflects the live per-view collapse flag so emission can render the chevron and
/// hidden-region state without a second fold source.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FoldRange {
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
    pub(crate) collapsed: bool,
}

/// Returns leading whitespace width in columns, or `None` for blank/whitespace-only lines.
#[cfg(test)]
pub(super) fn non_blank_indent(line: &str, tab_spaces: usize) -> Option<usize> {
    let step = tab_spaces.max(1);
    let mut col = 0_usize;
    for ch in line.chars() {
        match ch {
            ' ' => col += 1,
            '\t' => col += step - (col % step),
            _ => return Some(col),
        }
    }
    None
}

#[cfg(test)]
mod tests;
