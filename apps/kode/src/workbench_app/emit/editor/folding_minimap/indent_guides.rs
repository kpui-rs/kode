// @author kongweiguang
#![deny(unsafe_code)]

//! Active/inactive 1px vertical indent guide computation spanning enclosed blank lines.

/// One vertical indent guide column on a visual row, distinguishing active scope emphasis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IndentGuide {
    pub(crate) column: usize,
    pub(crate) active: bool,
}

/// Computes zero-based visual column positions for subtle vertical indent guides.
///
/// For a non-blank line indented by `N` visual columns with tab width `tab_spaces`,
/// guides are placed at `0, tab_spaces, 2 * tab_spaces, ...` strictly less than `N`.
#[cfg_attr(not(test), allow(dead_code, reason = "Wired once active-guide row emission connects in emit/editor.rs"))]
#[must_use]
pub(crate) fn indent_guide_columns(line: &str, tab_spaces: usize) -> Vec<usize> {
    if tab_spaces == 0 {
        return Vec::new();
    }
    let Some(visual_indent) = super::non_blank_indent(line, tab_spaces) else {
        return Vec::new();
    };
    let levels = visual_indent / tab_spaces;
    (0..levels).map(|level| level * tab_spaces).collect()
}

/// Computes active/inactive 1px indent guides for each row, spanning enclosed blank lines.
#[allow(dead_code, reason = "Used by editor row chrome once active-guide pass is wired")]
#[must_use]
pub(crate) fn compute_indent_guides(
    lines: &[&str],
    cursor_line_idx: usize,
    tab_spaces: usize,
) -> Vec<Vec<IndentGuide>> {
    if lines.is_empty() || tab_spaces == 0 {
        return Vec::new();
    }
    let mut indents: Vec<Option<usize>> = lines
        .iter()
        .map(|l| super::non_blank_indent(l, tab_spaces).map(|cols| cols / tab_spaces))
        .collect();
    // Propagate minimum surrounding scope depth across interior blank lines.
    let mut last_seen = 0_usize;
    let mut left_levels = vec![0_usize; lines.len()];
    for (idx, level) in indents.iter().enumerate() {
        if let Some(d) = *level {
            last_seen = d;
        }
        left_levels[idx] = last_seen;
    }
    last_seen = 0_usize;
    for idx in (0..lines.len()).rev() {
        if let Some(d) = indents[idx] {
            last_seen = d;
        } else {
            indents[idx] = Some(left_levels[idx].min(last_seen));
        }
    }
    let active_level = indents
        .get(cursor_line_idx)
        .copied()
        .flatten()
        .and_then(|d| d.checked_sub(1));
    indents
        .into_iter()
        .map(|levels| {
            let count = levels.unwrap_or(0);
            (0..count)
                .map(|lvl| IndentGuide {
                    column: lvl * tab_spaces,
                    active: active_level == Some(lvl),
                })
                .collect()
        })
        .collect()
}
