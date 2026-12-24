// @author kongweiguang

//! Pure editing-command helpers: smart home, line move, duplicate, indent/outdent,
//! fold toggle delegation, and undo-group boundary classification.
//!
//! Every helper is a pure function over text and cursor state so the document owner
//! can apply the resulting edit through the single `kode_buffer` transaction pipeline.

mod lines;

use kode_buffer::ByteOffset;
use lines::{
    CommandLine, join_command_lines, preferred_line_ending, split_command_lines, swap_line_content,
};
use std::borrow::Cow;

/// Indentation unit policy for indent/outdent commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentUnit {
    /// Insert or remove spaces up to the configured width.
    Spaces(u8),
    /// Insert or remove one tab character.
    Tab,
}

impl IndentUnit {
    /// Returns the indent string inserted at the start of a line.
    #[must_use]
    pub fn indent_str(self) -> &'static str {
        match self {
            Self::Spaces(2) => "  ",
            Self::Spaces(4) => "    ",
            Self::Spaces(8) => "        ",
            Self::Spaces(_) => "    ",
            Self::Tab => "\t",
        }
    }

    /// Returns the display width of one indent unit.
    #[must_use]
    pub const fn width(self) -> u8 {
        match self {
            Self::Spaces(width) => width,
            Self::Tab => 4,
        }
    }
}

/// Undo-group boundary classification for typing-burst coalescing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoGroupKind {
    /// Continuous typing of non-whitespace characters.
    TypingBurst,
    /// Whitespace insertion (space or tab).
    Whitespace,
    /// Newline insertion splits the current burst.
    Newline,
    /// Explicit command (delete, paste, indent, move line) always starts a new group.
    ExplicitCommand,
}

/// Classifies whether a new edit continues the current undo group or starts a new one.
#[must_use]
pub fn classify_undo_group(
    previous: Option<UndoGroupKind>,
    inserted_text: &str,
    is_explicit_command: bool,
) -> UndoGroupKind {
    if is_explicit_command {
        return UndoGroupKind::ExplicitCommand;
    }
    if inserted_text.contains('\n') || inserted_text.contains('\r') {
        return UndoGroupKind::Newline;
    }
    if inserted_text.chars().all(|ch| ch == ' ' || ch == '\t') {
        return UndoGroupKind::Whitespace;
    }
    match previous {
        Some(UndoGroupKind::TypingBurst) => UndoGroupKind::TypingBurst,
        _ => UndoGroupKind::TypingBurst,
    }
}

/// Returns `true` when consecutive edits with these classifications share one undo group.
#[must_use]
pub const fn undo_groups_merge(previous: UndoGroupKind, next: UndoGroupKind) -> bool {
    matches!(
        (previous, next),
        (UndoGroupKind::TypingBurst, UndoGroupKind::TypingBurst)
            | (UndoGroupKind::Whitespace, UndoGroupKind::Whitespace)
    )
}

/// Computes the smart-home target column for one line.
///
/// Toggles between the first non-whitespace byte column and column 0. When the cursor
/// is exactly at the first non-whitespace character, the target is column 0; otherwise
/// the target is the first non-whitespace character (or column 0 for all-whitespace lines).
#[must_use]
pub fn smart_home_column(line: &str, current_column: usize) -> usize {
    let first_non_ws = line
        .char_indices()
        .find(|(_, ch)| !ch.is_whitespace())
        .map_or(0, |(index, _)| index);
    let current = current_column.min(line.len());
    if current == first_non_ws {
        0
    } else {
        first_non_ws
    }
}

/// Result of a line-move command: the edited text and the new cursor line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineMoveResult {
    /// Full document text after the move.
    pub text: String,
    /// Zero-based line index where the cursor should land.
    pub cursor_line: u64,
    /// Byte offset of the cursor within the new text.
    pub cursor_byte: ByteOffset,
}

/// Moves the selected line range up by one line. Returns `None` at the top boundary.
#[must_use]
pub fn move_lines_up(text: &str, start_line: u64, end_line: u64) -> Option<LineMoveResult> {
    move_lines(text, start_line, end_line, true)
}

/// Moves the selected line range down by one line. Returns `None` at the bottom boundary.
#[must_use]
pub fn move_lines_down(text: &str, start_line: u64, end_line: u64) -> Option<LineMoveResult> {
    move_lines(text, start_line, end_line, false)
}

fn move_lines(text: &str, start_line: u64, end_line: u64, up: bool) -> Option<LineMoveResult> {
    let mut owned = split_command_lines(text);
    let line_count = owned.len() as u64;
    if start_line >= line_count || end_line >= line_count || start_line > end_line {
        return None;
    }
    if up && start_line == 0 {
        return None;
    }
    if !up && end_line + 1 >= line_count {
        return None;
    }
    let (new_start, _new_end) = if up {
        for line in start_line..=end_line {
            swap_line_content(&mut owned, line as usize, (line - 1) as usize);
        }
        (start_line - 1, end_line - 1)
    } else {
        for line in (start_line..=end_line).rev() {
            swap_line_content(&mut owned, line as usize, (line + 1) as usize);
        }
        (start_line + 1, end_line + 1)
    };
    let new_text = join_command_lines(&owned);
    let cursor_byte = line_start_offset(&new_text, new_start);
    Some(LineMoveResult {
        text: new_text,
        cursor_line: new_start,
        cursor_byte,
    })
}

/// Duplicates the selected line range directly below itself.
#[must_use]
pub fn duplicate_lines(text: &str, start_line: u64, end_line: u64) -> Option<LineMoveResult> {
    let mut owned = split_command_lines(text);
    let line_count = owned.len() as u64;
    if start_line >= line_count || end_line >= line_count || start_line > end_line {
        return None;
    }
    let duplicated: Vec<Cow<'_, str>> = owned[start_line as usize..=end_line as usize]
        .iter()
        .map(|line| line.content.clone())
        .collect();
    let insert_at = (end_line + 1) as usize;
    let inserting_at_end = insert_at == owned.len();
    let inserted_ending = preferred_line_ending(text);
    if inserting_at_end && let Some(last) = owned.last_mut() {
        last.ending = inserted_ending;
    }
    let duplicated_len = duplicated.len();
    for (offset, content) in duplicated.into_iter().enumerate() {
        let ending = if inserting_at_end && offset + 1 == duplicated_len {
            ""
        } else {
            inserted_ending
        };
        owned.insert(insert_at + offset, CommandLine { content, ending });
    }
    let new_text = join_command_lines(&owned);
    let cursor_line = end_line + 1;
    let cursor_byte = line_start_offset(&new_text, cursor_line);
    Some(LineMoveResult {
        text: new_text,
        cursor_line,
        cursor_byte,
    })
}

/// Indents every line in `[start_line, end_line]` by one unit.
#[must_use]
pub fn indent_lines(
    text: &str,
    start_line: u64,
    end_line: u64,
    unit: IndentUnit,
) -> Option<LineMoveResult> {
    transform_lines(text, start_line, end_line, |line| {
        format!("{}{}", unit.indent_str(), line)
    })
}

/// Outdents every line in `[start_line, end_line]` by up to one unit.
#[must_use]
pub fn outdent_lines(
    text: &str,
    start_line: u64,
    end_line: u64,
    unit: IndentUnit,
) -> Option<LineMoveResult> {
    transform_lines(text, start_line, end_line, |line| outdent_line(line, unit))
}

fn outdent_line(line: &str, unit: IndentUnit) -> String {
    match unit {
        IndentUnit::Tab => line.strip_prefix('\t').unwrap_or(line).to_string(),
        IndentUnit::Spaces(width) => {
            let mut removed = 0_u8;
            let mut byte_index = 0_usize;
            for (index, ch) in line.char_indices() {
                if ch == ' ' && removed < width {
                    removed += 1;
                    byte_index = index + 1;
                } else {
                    break;
                }
            }
            line[byte_index..].to_string()
        }
    }
}

fn transform_lines(
    text: &str,
    start_line: u64,
    end_line: u64,
    transform: impl Fn(&str) -> String,
) -> Option<LineMoveResult> {
    let mut owned = split_command_lines(text);
    let line_count = owned.len() as u64;
    if start_line >= line_count || end_line >= line_count || start_line > end_line {
        return None;
    }
    for line in start_line..=end_line {
        let index = line as usize;
        owned[index].content = Cow::Owned(transform(&owned[index].content));
    }
    let new_text = join_command_lines(&owned);
    let cursor_byte = line_start_offset(&new_text, start_line);
    Some(LineMoveResult {
        text: new_text,
        cursor_line: start_line,
        cursor_byte,
    })
}

/// Returns the byte offset of the start of `line` within `text`.
#[must_use]
pub fn line_start_offset(text: &str, line: u64) -> ByteOffset {
    let mut offset = 0_u64;
    for (index, segment) in split_command_lines(text).iter().enumerate() {
        if index as u64 == line {
            return ByteOffset(offset);
        }
        offset = offset
            .saturating_add(segment.content.len() as u64)
            .saturating_add(segment.ending.len() as u64);
    }
    ByteOffset(text.len() as u64)
}

/// Delegates a fold toggle to the folding map and reports whether anything changed.
#[must_use]
pub fn toggle_fold(folding: &mut crate::FoldingMap, start_line: u64) -> bool {
    let region = folding
        .regions()
        .iter()
        .find(|region| region.start_line() == start_line)
        .copied();
    match region {
        Some(region) if region.is_collapsed() => folding.unfold(start_line),
        Some(_) => folding.fold(start_line),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Smart home toggles between first non-whitespace and column zero.
    #[test]
    fn smart_home_toggles_between_indent_and_column_zero() {
        let line = "    let x = 1;";
        assert_eq!(smart_home_column(line, 0), 4);
        assert_eq!(smart_home_column(line, 2), 4);
        assert_eq!(smart_home_column(line, 4), 0);
        assert_eq!(smart_home_column(line, 10), 4);
        assert_eq!(smart_home_column("", 0), 0);
        assert_eq!(smart_home_column("   ", 2), 0);
    }

    /// Move line up/down swaps adjacent lines and respects boundaries.
    #[test]
    fn move_lines_up_and_down_resp_boundaries() {
        let text = "a\nb\nc";
        let up = move_lines_up(text, 1, 1).unwrap();
        assert_eq!(up.text, "b\na\nc");
        assert_eq!(up.cursor_line, 0);
        assert!(move_lines_up(text, 0, 0).is_none());

        let down = move_lines_down(text, 0, 0).unwrap();
        assert_eq!(down.text, "b\na\nc");
        assert_eq!(down.cursor_line, 1);
        assert!(move_lines_down(text, 2, 2).is_none());
    }

    /// Move a multi-line range up and down as a block.
    #[test]
    fn move_line_range_as_block() {
        let text = "a\nb\nc\nd";
        let up = move_lines_up(text, 1, 2).unwrap();
        assert_eq!(up.text, "b\nc\na\nd");
        let down = move_lines_down(text, 1, 2).unwrap();
        assert_eq!(down.text, "a\nd\nb\nc");
    }

    /// Duplicate lines inserts a copy directly below the selection.
    #[test]
    fn duplicate_lines_copies_range_below() {
        let text = "a\nb\nc";
        let result = duplicate_lines(text, 0, 1).unwrap();
        assert_eq!(result.text, "a\nb\na\nb\nc");
        assert_eq!(result.cursor_line, 2);
        let single = duplicate_lines(text, 2, 2).unwrap();
        assert_eq!(single.text, "a\nb\nc\nc");
    }

    /// Indent and outdent respect spaces vs tab settings.
    #[test]
    fn indent_outdent_respect_units() {
        let text = "a\nb";
        let indented = indent_lines(text, 0, 1, IndentUnit::Spaces(2)).unwrap();
        assert_eq!(indented.text, "  a\n  b");
        let outdented = outdent_lines(&indented.text, 0, 1, IndentUnit::Spaces(2)).unwrap();
        assert_eq!(outdented.text, "a\nb");

        let tab_indented = indent_lines(text, 0, 0, IndentUnit::Tab).unwrap();
        assert_eq!(tab_indented.text, "\ta\nb");
        let tab_outdented = outdent_lines(&tab_indented.text, 0, 0, IndentUnit::Tab).unwrap();
        assert_eq!(tab_outdented.text, "a\nb");

        let partial = outdent_lines(" a", 0, 0, IndentUnit::Spaces(4)).unwrap();
        assert_eq!(partial.text, "a");
    }

    /// Undo-group classification separates typing bursts, whitespace, newlines, and commands.
    #[test]
    fn undo_group_classification_splits_bursts() {
        assert_eq!(
            classify_undo_group(None, "a", false),
            UndoGroupKind::TypingBurst
        );
        assert_eq!(
            classify_undo_group(Some(UndoGroupKind::TypingBurst), "b", false),
            UndoGroupKind::TypingBurst
        );
        assert_eq!(
            classify_undo_group(Some(UndoGroupKind::TypingBurst), " ", false),
            UndoGroupKind::Whitespace
        );
        assert_eq!(
            classify_undo_group(Some(UndoGroupKind::TypingBurst), "\n", false),
            UndoGroupKind::Newline
        );
        assert_eq!(
            classify_undo_group(Some(UndoGroupKind::TypingBurst), "x", true),
            UndoGroupKind::ExplicitCommand
        );
        assert!(undo_groups_merge(
            UndoGroupKind::TypingBurst,
            UndoGroupKind::TypingBurst
        ));
        assert!(!undo_groups_merge(
            UndoGroupKind::TypingBurst,
            UndoGroupKind::Newline
        ));
        assert!(!undo_groups_merge(
            UndoGroupKind::Whitespace,
            UndoGroupKind::TypingBurst
        ));
    }

    /// Fold toggle delegates to the folding map and reports changes.
    #[test]
    fn fold_toggle_delegates_to_folding_map() {
        let mut folding = crate::FoldingMap::from_lines(["fn main() {", "  body();", "}"]);
        assert!(toggle_fold(&mut folding, 0));
        assert!(folding.regions().iter().any(|r| r.is_collapsed()));
        assert!(toggle_fold(&mut folding, 0));
        assert!(!folding.regions().iter().any(|r| r.is_collapsed()));
        assert!(!toggle_fold(&mut folding, 99));
    }
}
