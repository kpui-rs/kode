// @author kongweiguang
#![deny(unsafe_code)]

//! OSC-133 command block tracker with output folding, exit stripes, duration badges, and jumps.

use crate::vt_parser::Osc133Event;

/// Minimum output line count before a command block exposes a fold chevron.
pub const MIN_FOLDABLE_OUTPUT_LINES: u64 = 3;
/// Minimum execution duration (ms) before rendering the inline duration badge.
pub const MIN_DURATION_BADGE_MS: u64 = 50;

/// Metadata for one shell command demarcated by OSC-133 (`A`/`B`/`C`/`D`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandBlock {
    /// Monotonic block identifier.
    pub id: u64,
    /// Absolute row where `133;A` (prompt start) arrived.
    pub prompt_abs_row: u64,
    /// Absolute row where `133;B` (command input start) arrived.
    pub cmd_abs_row: u64,
    /// First output row (`133;C`), if emitted.
    pub output_start_row: Option<u64>,
    /// Inclusive last output row (`133;D`), if completed.
    pub output_end_row: Option<u64>,
    /// Exit status reported by `133;D;<code>`, if completed.
    pub exit_code: Option<i32>,
    /// Start timestamp in monotonic/wall milliseconds.
    pub started_at_ms: u64,
    /// Elapsed command duration in milliseconds once finished.
    pub duration_ms: Option<u64>,
    /// Whether the block's output lines are collapsed in the UI.
    pub folded: bool,
    /// Bounded preview of the command text.
    pub command_preview: String,
}

impl CommandBlock {
    /// Returns total output line count when start and end rows are known.
    #[must_use]
    pub const fn output_line_count(&self) -> u64 {
        match (self.output_start_row, self.output_end_row) {
            (Some(s), Some(e)) if e >= s => e - s + 1,
            _ => 0,
        }
    }

    /// Returns whether this block can be folded (`>= MIN_FOLDABLE_OUTPUT_LINES`).
    #[must_use]
    pub const fn is_foldable(&self) -> bool {
        self.output_line_count() >= MIN_FOLDABLE_OUTPUT_LINES
    }

    /// Returns hidden output line count when folded, or `0` when expanded.
    #[must_use]
    pub const fn hidden_lines(&self) -> u64 {
        if self.folded && self.is_foldable() {
            self.output_line_count()
        } else {
            0
        }
    }

    /// Returns formatted duration badge text when duration is `>= MIN_DURATION_BADGE_MS`.
    #[must_use]
    pub fn duration_badge(&self) -> Option<String> {
        let ms = self.duration_ms?;
        if ms < MIN_DURATION_BADGE_MS {
            return None;
        }
        if ms < 1_000 {
            Some(format!("{ms} ms"))
        } else {
            Some(format!("{:.1} s", ms as f64 / 1_000.0))
        }
    }
}

/// Ordered registry tracking OSC-133 command blocks with binary-search navigation.
#[derive(Clone, Debug, Default)]
pub struct CommandBlockTracker {
    next_id: u64,
    max_blocks: usize,
    blocks: Vec<CommandBlock>,
    active_index: Option<usize>,
}

impl CommandBlockTracker {
    /// Creates a new tracker retaining up to `max_blocks` completed blocks.
    #[must_use]
    pub fn new(max_blocks: usize) -> Self {
        Self {
            next_id: 1,
            max_blocks: max_blocks.max(1),
            blocks: Vec::new(),
            active_index: None,
        }
    }

    /// Applies one OSC-133 event observed at `abs_row` and `now_ms`.
    pub fn apply_event(&mut self, event: Osc133Event, abs_row: u64, now_ms: u64) {
        match event {
            Osc133Event::PromptStart => {
                let id = self.next_id;
                self.next_id = self.next_id.saturating_add(1);
                if self.blocks.len() >= self.max_blocks {
                    self.blocks.remove(0);
                }
                self.blocks.push(CommandBlock {
                    id,
                    prompt_abs_row: abs_row,
                    cmd_abs_row: abs_row,
                    output_start_row: None,
                    output_end_row: None,
                    exit_code: None,
                    started_at_ms: now_ms,
                    duration_ms: None,
                    folded: false,
                    command_preview: String::new(),
                });
                self.active_index = Some(self.blocks.len() - 1);
            }
            Osc133Event::CommandStart => {
                if let Some(idx) = self.active_index
                    && let Some(block) = self.blocks.get_mut(idx)
                {
                    block.cmd_abs_row = abs_row;
                    block.started_at_ms = now_ms;
                }
            }
            Osc133Event::OutputStart => {
                if let Some(idx) = self.active_index
                    && let Some(block) = self.blocks.get_mut(idx)
                {
                    block.output_start_row = Some(abs_row);
                    block.started_at_ms = now_ms;
                }
            }
            Osc133Event::CommandFinished { exit_code } => {
                if let Some(idx) = self.active_index.take()
                    && let Some(block) = self.blocks.get_mut(idx)
                {
                    block.exit_code = exit_code;
                    block.duration_ms = Some(now_ms.saturating_sub(block.started_at_ms));
                    if let Some(start) = block.output_start_row {
                        block.output_end_row = Some(abs_row.max(start));
                    }
                }
            }
        }
    }

    /// Shifts retained block rows upward when bounded scrollback drops `rows` oldest lines.
    pub fn shift_rows_up(&mut self, rows: u64) {
        if rows == 0 || self.blocks.is_empty() {
            return;
        }
        let active_id = self.active_index.and_then(|idx| self.blocks.get(idx)).map(|b| b.id);
        let mut retained = Vec::with_capacity(self.blocks.len());
        for mut block in self.blocks.drain(..) {
            let max_row = block
                .output_end_row
                .or(block.output_start_row)
                .unwrap_or(block.prompt_abs_row);
            if max_row < rows {
                continue;
            }
            block.prompt_abs_row = block.prompt_abs_row.saturating_sub(rows);
            block.cmd_abs_row = block.cmd_abs_row.saturating_sub(rows);
            block.output_start_row = block.output_start_row.map(|r| r.saturating_sub(rows));
            block.output_end_row = block.output_end_row.map(|r| r.saturating_sub(rows));
            retained.push(block);
        }
        self.active_index = active_id.and_then(|id| retained.iter().position(|b| b.id == id));
        self.blocks = retained;
    }

    /// Toggles folding for `block_id` when foldable; returns the new folded state.
    pub fn toggle_fold(&mut self, block_id: u64) -> Option<bool> {
        let block = self.blocks.iter_mut().find(|b| b.id == block_id)?;
        if !block.is_foldable() {
            return Some(false);
        }
        block.folded = !block.folded;
        Some(block.folded)
    }

    /// Binary-searches the previous command block strictly before `abs_row` (`Ctrl+Up`).
    #[must_use]
    pub fn prev_block_row(&self, abs_row: u64) -> Option<u64> {
        let idx = self.blocks.partition_point(|b| b.prompt_abs_row < abs_row);
        idx.checked_sub(1).map(|i| self.blocks[i].prompt_abs_row)
    }

    /// Binary-searches the next command block strictly after `abs_row` (`Ctrl+Down`).
    #[must_use]
    pub fn next_block_row(&self, abs_row: u64) -> Option<u64> {
        let idx = self.blocks.partition_point(|b| b.prompt_abs_row <= abs_row);
        self.blocks.get(idx).map(|b| b.prompt_abs_row)
    }

    /// Returns all retained blocks in chronological order.
    #[must_use]
    pub fn blocks(&self) -> &[CommandBlock] {
        &self.blocks
    }

    /// Returns the total count of hidden lines across all folded blocks.
    #[must_use]
    pub fn total_hidden_lines(&self) -> u64 {
        self.blocks.iter().map(CommandBlock::hidden_lines).sum()
    }
}
