// @author kongweiguang
#![deny(unsafe_code)]

//! Two-way and diff3 inline Git merge conflict parser and atomic `UndoTree` resolver.
//!
//! Parses `<<<<<<<` / `=======` / `>>>>>>>` and diff3 `<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`
//! blocks with exact byte and 0-based line spans while fast-exiting on clean files so normal
//! documents incur zero allocation overhead.

use kode_buffer::ByteOffset;
use kode_core::i18n::ArgValue;

use crate::workbench_app::i18n::{tr, tr_args};
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::messages::feedback::current_epoch_ms;
use crate::workbench_app::services::notifications::ToastSeverity;

/// Marker prefix opening a Git conflict block.
pub(crate) const CONFLICT_START_MARKER: &str = "<<<<<<<";
/// Marker prefix introducing the common-ancestor section in diff3 conflict blocks.
pub(crate) const CONFLICT_BASE_MARKER: &str = "|||||||";
/// Marker prefix separating current (or base) lines from incoming lines.
pub(crate) const CONFLICT_SEP_MARKER: &str = "=======";
/// Marker prefix closing a Git conflict block.
pub(crate) const CONFLICT_END_MARKER: &str = ">>>>>>>";

/// Bit flag in `Route<u64>` payloads indicating a 0-based `start_line` target instead of `block_id`.
const TARGET_START_LINE_BIT: u64 = 1_u64 << 63;

/// Resolution strategy chosen from the inline merge conflict action strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConflictChoice {
    /// Keep only the current (`HEAD`) side and discard markers (and diff3 base lines).
    Current,
    /// Keep only the incoming side and discard markers (and diff3 base lines).
    Incoming,
    /// Keep current lines followed immediately by incoming lines, discarding markers and base.
    Both,
}

impl ConflictChoice {
    /// Encodes the choice into the low 2 bits of a `Route<u64>` payload.
    #[must_use]
    pub(crate) const fn code(self) -> u64 {
        match self {
            Self::Current => 0,
            Self::Incoming => 1,
            Self::Both => 2,
        }
    }

    /// Decodes the low 2 bits of a `Route<u64>` payload without aliasing unknown values.
    #[must_use]
    pub(crate) const fn from_code(code: u64) -> Option<Self> {
        match code {
            0 => Some(Self::Current),
            1 => Some(Self::Incoming),
            2 => Some(Self::Both),
            _ => None,
        }
    }

    /// Returns the Fluent key for the button and toast action label.
    #[must_use]
    pub(crate) const fn label_key(self) -> &'static str {
        match self {
            Self::Current => "git-merge-inline-accept-current",
            Self::Incoming => "git-merge-inline-accept-incoming",
            Self::Both => "git-merge-inline-accept-both",
        }
    }
}

/// Identifies which conflict block to resolve inside the active document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MergeConflictTarget {
    /// 0-based sequential index among valid complete conflict blocks in the document.
    BlockId(usize),
    /// 0-based line number of the block's `<<<<<<<` marker (scroll-safe across viewports).
    StartLine(usize),
}

/// Packs `(target, choice)` losslessly into a `Route<u64>` payload.
#[must_use]
pub(crate) const fn pack_resolve_target(target: MergeConflictTarget, choice: ConflictChoice) -> u64 {
    let payload = match target {
        MergeConflictTarget::BlockId(id) => (id as u64) << 2,
        MergeConflictTarget::StartLine(line) => TARGET_START_LINE_BIT | ((line as u64) << 2),
    };
    payload | choice.code()
}

/// Packs a sequential `block_id` and `choice` into a `Route<u64>` payload.
#[cfg(test)]
#[must_use]
pub(crate) const fn pack_conflict_action(block_id: usize, choice: ConflictChoice) -> u64 {
    pack_resolve_target(MergeConflictTarget::BlockId(block_id), choice)
}

/// Decodes a `Route<u64>` payload back into `(target, choice)`.
#[must_use]
pub(crate) const fn unpack_resolve_target(packed: u64) -> Option<(MergeConflictTarget, ConflictChoice)> {
    let Some(choice) = ConflictChoice::from_code(packed & 0b11) else {
        return None;
    };
    let index = ((packed & !TARGET_START_LINE_BIT) >> 2) as usize;
    let target = if (packed & TARGET_START_LINE_BIT) != 0 {
        MergeConflictTarget::StartLine(index)
    } else {
        MergeConflictTarget::BlockId(index)
    };
    Some((target, choice))
}

/// Exact line and byte span of one parsed 2-way or diff3 Git merge conflict block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConflictBlock {
    /// 0-based sequential index of this complete block inside the document.
    pub(crate) id: usize,
    /// 0-based line number of the opening `<<<<<<<` marker.
    pub(crate) start_line: usize,
    /// 0-based line number of the diff3 `|||||||` base marker when present.
    pub(crate) base_line: Option<usize>,
    /// 0-based line number of the `=======` separator marker.
    pub(crate) sep_line: usize,
    /// 0-based line number of the closing `>>>>>>>` marker.
    pub(crate) end_line: usize,
    /// Inclusive byte offset where the `<<<<<<<` line begins.
    pub(crate) start_byte: usize,
    /// Exclusive byte offset immediately after the `>>>>>>>` line (including trailing newline).
    pub(crate) end_byte: usize,
    /// Raw text between `<<<<<<<` and `|||||||` (or `=======`), preserving original line endings.
    pub(crate) current_text: String,
    /// Raw text between `=======` and `>>>>>>>`, preserving original line endings.
    pub(crate) incoming_text: String,
    /// Optional label following `<<<<<<<` (for example `HEAD`).
    pub(crate) current_label: String,
    /// Optional label following `>>>>>>>` (for example `feature`).
    pub(crate) incoming_label: String,
}

/// Single-transaction byte replacement resolving one merge conflict block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConflictResolutionEdit {
    pub(crate) block_id: usize,
    pub(crate) start_byte: usize,
    pub(crate) end_byte: usize,
    pub(crate) replacement: String,
    pub(crate) choice: ConflictChoice,
}

/// Returns the trimmed marker label if `raw_line` begins with a real Git conflict marker.
///
/// Requires either end-of-line or ASCII horizontal whitespace immediately after `marker` so
/// source literals like `<<<<<<<foo` or `========` are not misclassified as conflict boundaries.
#[must_use]
pub(crate) fn match_conflict_marker<'a>(raw_line: &'a str, marker: &str) -> Option<&'a str> {
    let without_lf = raw_line.strip_suffix('\n').unwrap_or(raw_line);
    let line = without_lf.strip_suffix('\r').unwrap_or(without_lf);
    if !line.starts_with(marker) {
        return None;
    }
    let rest = &line[marker.len()..];
    if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
        Some(rest.trim())
    } else {
        None
    }
}

/// Parses all complete 2-way and diff3 conflict blocks in `text`.
///
/// Fast-exits with zero allocations whenever `<<<<<<<` does not occur in `text`. Unclosed or
/// stray markers are ignored safely; a second `<<<<<<<` before `>>>>>>>` discards the unclosed
/// opener and starts tracking from the new marker.
#[must_use]
pub(crate) fn parse_conflict_blocks(text: &str) -> Vec<ConflictBlock> {
    if !text.contains(CONFLICT_START_MARKER) {
        return Vec::new();
    }
    let mut blocks = Vec::new();
    let mut open: Option<OpenConflict> = None;
    let mut byte_pos = 0_usize;
    let mut line_idx = 0_usize;

    while byte_pos < text.len() {
        let line_end = text[byte_pos..]
            .find('\n')
            .map_or(text.len(), |rel| byte_pos + rel + 1);
        let raw_line = &text[byte_pos..line_end];

        if let Some(label) = match_conflict_marker(raw_line, CONFLICT_START_MARKER) {
            open = Some(OpenConflict {
                start_line: line_idx,
                start_byte: byte_pos,
                current_start: line_end,
                current_end: None,
                base_line: None,
                sep_line: None,
                incoming_start: None,
                current_label: label.to_owned(),
            });
        } else if let Some(state) = open.as_mut() {
            if state.sep_line.is_none()
                && state.base_line.is_none()
                && match_conflict_marker(raw_line, CONFLICT_BASE_MARKER).is_some()
            {
                state.base_line = Some(line_idx);
                state.current_end = Some(byte_pos);
            } else if state.sep_line.is_none()
                && match_conflict_marker(raw_line, CONFLICT_SEP_MARKER).is_some()
            {
                state.sep_line = Some(line_idx);
                if state.current_end.is_none() {
                    state.current_end = Some(byte_pos);
                }
                state.incoming_start = Some(line_end);
            } else if state.sep_line.is_some()
                && let Some(label) = match_conflict_marker(raw_line, CONFLICT_END_MARKER)
                && let (Some(current_end), Some(sep_line), Some(incoming_start)) =
                    (state.current_end, state.sep_line, state.incoming_start)
            {
                let id = blocks.len();
                blocks.push(ConflictBlock {
                    id,
                    start_line: state.start_line,
                    base_line: state.base_line,
                    sep_line,
                    end_line: line_idx,
                    start_byte: state.start_byte,
                    end_byte: line_end,
                    current_text: text[state.current_start..current_end].to_owned(),
                    incoming_text: text[incoming_start..byte_pos].to_owned(),
                    current_label: std::mem::take(&mut state.current_label),
                    incoming_label: label.to_owned(),
                });
                open = None;
            }
        }

        byte_pos = line_end;
        line_idx += 1;
    }

    blocks
}

struct OpenConflict {
    start_line: usize,
    start_byte: usize,
    current_start: usize,
    current_end: Option<usize>,
    base_line: Option<usize>,
    sep_line: Option<usize>,
    incoming_start: Option<usize>,
    current_label: String,
}

/// Computes the exact replacement edit for sequential conflict `block_id`.
#[cfg(test)]
#[must_use]
pub(crate) fn resolve_conflict_edit(
    text: &str,
    block_id: usize,
    choice: ConflictChoice,
) -> Option<ConflictResolutionEdit> {
    resolve_conflict_edit_for_target(text, MergeConflictTarget::BlockId(block_id), choice)
}

/// Computes the exact replacement edit matching `target` (`BlockId` or scroll-safe `StartLine`).
#[must_use]
pub(crate) fn resolve_conflict_edit_for_target(
    text: &str,
    target: MergeConflictTarget,
    choice: ConflictChoice,
) -> Option<ConflictResolutionEdit> {
    let blocks = parse_conflict_blocks(text);
    let block = match target {
        MergeConflictTarget::BlockId(id) => blocks.into_iter().find(|b| b.id == id)?,
        MergeConflictTarget::StartLine(line) => blocks.into_iter().find(|b| b.start_line == line)?,
    };
    let mut replacement = match choice {
        ConflictChoice::Current => block.current_text,
        ConflictChoice::Incoming => block.incoming_text,
        ConflictChoice::Both => format!("{}{}", block.current_text, block.incoming_text),
    };
    // Avoid inventing a trailing blank line when the closing marker sat at EOF without `\n`.
    if !text[..block.end_byte].ends_with('\n') {
        if replacement.ends_with("\r\n") {
            replacement.truncate(replacement.len() - 2);
        } else if replacement.ends_with('\n') {
            replacement.pop();
        }
    }
    Some(ConflictResolutionEdit {
        block_id: block.id,
        start_byte: block.start_byte,
        end_byte: block.end_byte,
        replacement,
        choice,
    })
}

/// Resolves one conflict block in the active document as a single undoable edit and emits a toast.
pub(crate) fn reduce_resolve_merge_conflict(
    state: &mut WorkbenchState,
    packed: u64,
) -> Result<(), String> {
    let Some((target, choice)) = unpack_resolve_target(packed) else {
        return Ok(());
    };
    let resolved_block_id = {
        let mut controller = state
            .controller
            .try_borrow_mut()
            .map_err(|_| "workbench controller is already borrowed".to_owned())?;
        let Some((source, _rev)) = controller.active_document_snapshot() else {
            return Ok(());
        };
        let Some(edit) = resolve_conflict_edit_for_target(&source, target, choice) else {
            return Ok(());
        };
        controller.apply_active_atomic_undo_edit(
            ByteOffset(edit.start_byte as u64),
            ByteOffset(edit.end_byte as u64),
            &edit.replacement,
        )?;
        edit.block_id
    };
    let action_label = tr(choice.label_key());
    let toast = tr_args(
        "git-merge-inline-resolved-indexed-toast",
        &[
            ("index", ArgValue::Int((resolved_block_id + 1) as i64)),
            ("action", ArgValue::Str(&action_label)),
        ],
    );
    state.shell.notifications.push_bridged_notice(
        ToastSeverity::Success,
        &toast,
        "Git",
        current_epoch_ms(),
    );
    Ok(())
}

#[cfg(test)]
#[path = "conflict_tests.rs"]
mod tests;
