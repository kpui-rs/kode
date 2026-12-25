// @author kongweiguang
#![deny(unsafe_code)]

//! Non-destructive `FilterLinesProjection` mapping visible physical line numbers without
//! copying buffer text, keeping the actively edited line pinned until the cursor moves away.

/// Folded range of non-matching physical lines rendered as a single `1px` dashed divider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HiddenLineGap {
    pub start_line: u64,
    pub end_line: u64,
}

impl HiddenLineGap {
    /// Returns the number of hidden physical lines represented by this gap.
    #[must_use]
    pub const fn hidden_count(self) -> u64 {
        self.end_line.saturating_sub(self.start_line).saturating_add(1)
    }
}

/// Logical-to-visible line projection backing the `Filter Lines` funnel toggle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilterLinesProjection {
    pub active: bool,
    pub context_lines: u64,
    /// Line kept visible while the user edits it even if edits stop matching the query.
    pub pinned_line: Option<u64>,
    pub visible_lines: Vec<u64>,
    pub hidden_gaps: Vec<HiddenLineGap>,
}

impl FilterLinesProjection {
    /// Creates an inactive projection with default `0` context lines.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            active: false,
            context_lines: 0,
            pinned_line: None,
            visible_lines: Vec::new(),
            hidden_gaps: Vec::new(),
        }
    }

    /// Recomputes `visible_lines` and `hidden_gaps` strictly from 0-based matching line indices.
    pub fn rebuild(&mut self, total_lines: u64, matching_lines: &[u64]) {
        self.visible_lines.clear();
        self.hidden_gaps.clear();
        if !self.active || total_lines == 0 {
            return;
        }
        let mut keep: Vec<u64> = Vec::with_capacity(matching_lines.len() + 1);
        for &line in matching_lines {
            if line >= total_lines {
                continue;
            }
            let start = line.saturating_sub(self.context_lines);
            let end = line
                .saturating_add(self.context_lines)
                .min(total_lines.saturating_sub(1));
            for l in start..=end {
                keep.push(l);
            }
        }
        if let Some(pinned) = self.pinned_line
            && pinned < total_lines
        {
            keep.push(pinned);
        }
        keep.sort_unstable();
        keep.dedup();
        self.hidden_gaps = compute_hidden_gaps(total_lines, &keep);
        self.visible_lines = keep;
    }

    /// Pins `line` while the user edits it in Filter Lines mode so it never vanishes mid-keystroke.
    pub fn pin_active_edit_line(&mut self, line: u64) {
        if self.active {
            self.pinned_line = Some(line);
        }
    }

    /// Updates cursor position; releases `pinned_line` once the cursor leaves that physical line.
    pub fn on_cursor_moved(
        &mut self,
        cursor_line: u64,
        total_lines: u64,
        matching_lines: &[u64],
    ) -> bool {
        if let Some(pinned) = self.pinned_line
            && pinned != cursor_line
        {
            self.pinned_line = None;
            self.rebuild(total_lines, matching_lines);
            return true;
        }
        false
    }

    /// Disables filtering and clears pinned state.
    pub fn clear(&mut self) {
        self.active = false;
        self.pinned_line = None;
        self.visible_lines.clear();
        self.hidden_gaps.clear();
    }

    /// Returns whether `physical_line` is currently visible under this projection.
    #[must_use]
    pub fn is_line_visible(&self, physical_line: u64) -> bool {
        if !self.active {
            return true;
        }
        self.visible_lines.binary_search(&physical_line).is_ok()
    }
}

fn compute_hidden_gaps(total_lines: u64, visible_sorted: &[u64]) -> Vec<HiddenLineGap> {
    let mut gaps = Vec::new();
    let mut cursor = 0_u64;
    for &vis in visible_sorted {
        if vis > cursor {
            gaps.push(HiddenLineGap {
                start_line: cursor,
                end_line: vis - 1,
            });
        }
        cursor = vis.saturating_add(1);
    }
    if cursor < total_lines {
        gaps.push(HiddenLineGap {
            start_line: cursor,
            end_line: total_lines - 1,
        });
    }
    gaps
}
