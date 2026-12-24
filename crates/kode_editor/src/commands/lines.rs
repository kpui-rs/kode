// @author kongweiguang

//! Position-based line content and terminator preservation for editing commands.

use std::borrow::Cow;

/// One content slice and the exact terminator occupying its original position.
#[derive(Clone, Debug)]
pub(super) struct CommandLine<'a> {
    pub(super) content: Cow<'a, str>,
    pub(super) ending: &'a str,
}

/// Splits content from terminators so editing never treats a CR as line content.
pub(super) fn split_command_lines(text: &str) -> Vec<CommandLine<'_>> {
    let mut lines = Vec::new();
    let mut start = 0_usize;
    for segment in text.split('\n') {
        let delimiter = start.saturating_add(segment.len());
        let has_lf = delimiter < text.len();
        let content_end = if has_lf && segment.ends_with('\r') {
            delimiter.saturating_sub(1)
        } else {
            delimiter
        };
        let ending_end = if has_lf {
            delimiter.saturating_add(1)
        } else {
            delimiter
        };
        lines.push(CommandLine {
            content: Cow::Borrowed(&text[start..content_end]),
            ending: &text[content_end..ending_end],
        });
        start = ending_end;
    }
    lines
}

/// Chooses the first existing style only for newly inserted separators.
pub(super) fn preferred_line_ending(text: &str) -> &'static str {
    if let Some(index) = text.find('\n') {
        return if index > 0 && text.as_bytes()[index - 1] == b'\r' {
            "\r\n"
        } else {
            "\n"
        };
    }
    "\n"
}

/// Rejoins content with the terminators retained at their document positions.
pub(super) fn join_command_lines(lines: &[CommandLine<'_>]) -> String {
    let capacity = lines
        .iter()
        .map(|line| line.content.len().saturating_add(line.ending.len()))
        .sum();
    let mut text = String::with_capacity(capacity);
    for line in lines {
        text.push_str(&line.content);
        text.push_str(line.ending);
    }
    text
}

/// Swaps only content, leaving each position's original line ending untouched.
pub(super) fn swap_line_content(lines: &mut [CommandLine<'_>], first: usize, second: usize) {
    let content = lines[first].content.clone();
    lines[first].content = std::mem::replace(&mut lines[second].content, content);
}
