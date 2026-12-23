// @author kongweiguang

//! Randomized piece-coordinate and multi-cursor history tests.

use super::next_random;
use crate::buffer::piece_table::{LinePosition, PieceTable};
use crate::{ByteOffset, Edit, EditTransaction, PieceSummary, TextBuffer, UndoTree};

#[test]
fn random_utf8_edits_keep_checkpoint_summaries_and_coordinates_exact() {
    let mut text = (0..5000)
        .map(|index| match index % 7 {
            0 => "你",
            1 => "好",
            2 => "🦀",
            3 => "x",
            4 => "\r",
            5 => "\n",
            _ => "λ",
        })
        .collect::<String>();
    let mut table = PieceTable::from_text(&text).unwrap_or_else(|error| panic!("{error}"));
    let inserts = ["x", "你好", "🦀", "\r\n", ""];
    let mut seed = 0x4d59_5df4_d0f3_3173;
    for iteration in 0..240 {
        let boundaries: Vec<usize> = text
            .char_indices()
            .map(|(at, _)| at)
            .chain(std::iter::once(text.len()))
            .collect();
        let first = (next_random(&mut seed) as usize) % boundaries.len();
        let second = (first + (next_random(&mut seed) as usize % 5)).min(boundaries.len() - 1);
        let start = boundaries[first];
        let end = boundaries[second];
        let insert = inserts[(next_random(&mut seed) as usize) % inserts.len()];
        table
            .replace(ByteOffset(start as u64), ByteOffset(end as u64), insert)
            .unwrap_or_else(|error| panic!("{error}"));
        text.replace_range(start..end, insert);
        assert_eq!(table.summary(), PieceSummary::from_utf8(&text));
        let current: Vec<usize> = text
            .char_indices()
            .map(|(at, _)| at)
            .chain(std::iter::once(text.len()))
            .collect();
        for _ in 0..2 {
            let offset = current[(next_random(&mut seed) as usize) % current.len()];
            let check = ByteOffset(offset as u64);
            assert!(table.is_boundary(check).is_ok());
            assert!(table.range_summary(0, check.0).is_ok());
            assert_eq!(
                table
                    .offset_to_line_col(check)
                    .unwrap_or_else(|error| panic!("{error:?}")),
                naive_position(&text, offset),
                "iteration={iteration}, offset={offset}, bytes={}, summary={:?}",
                text.len(),
                table.summary()
            );
        }
    }
}

fn naive_position(text: &str, offset: usize) -> LinePosition {
    let bytes = text.as_bytes();
    let mut effective = offset;
    if offset > 0 && offset < bytes.len() && bytes[offset - 1] == b'\r' && bytes[offset] == b'\n' {
        effective -= 1;
    }
    let mut line = 0_u64;
    let mut line_start = 0_usize;
    let mut previous_cr = false;
    for (at, character) in text[..effective].char_indices() {
        let next = at + character.len_utf8();
        match character {
            '\r' => {
                line += 1;
                line_start = next;
                previous_cr = true;
            }
            '\n' if previous_cr => {
                line_start = next;
                previous_cr = false;
            }
            '\n' => {
                line += 1;
                line_start = next;
                previous_cr = false;
            }
            _ => previous_cr = false,
        }
    }
    let column = &text[line_start..effective];
    LinePosition {
        line,
        byte_column: column.len() as u64,
        utf16_column: column.encode_utf16().count() as u64,
    }
}

#[test]
fn ten_thousand_deterministic_multi_cursor_edits_undo_and_redo_round_trip() {
    let initial = "seed text".to_owned();
    let mut reference = initial.clone();
    let mut buffer = TextBuffer::new(&initial).unwrap_or_else(|error| panic!("{error}"));
    let mut history = UndoTree::new();
    let mut seed = 0x1234_5678_9abc_def0;
    for _ in 0..2500 {
        let mut offsets = Vec::with_capacity(4);
        while offsets.len() < 4 {
            let candidate = (next_random(&mut seed) as usize) % (reference.len() + 1);
            if !offsets.contains(&candidate) {
                offsets.push(candidate);
            }
        }
        offsets.sort_unstable();
        let edits: Vec<Edit> = offsets
            .iter()
            .map(|offset| {
                let letter = char::from(b'a' + (next_random(&mut seed) % 26) as u8).to_string();
                Edit::new(
                    ByteOffset(*offset as u64),
                    ByteOffset(*offset as u64),
                    letter,
                )
            })
            .collect();
        let revision = buffer.revision();
        history
            .apply(
                &mut buffer,
                EditTransaction::new(revision, edits.clone(), None, None),
            )
            .unwrap_or_else(|error| panic!("{error}"));
        for edit in edits.iter().rev() {
            reference.insert_str(edit.start().0 as usize, edit.replacement());
        }
    }
    assert_eq!(buffer.read_text().unwrap_or_default(), reference);
    for _ in 0..2500 {
        assert!(history.undo(&mut buffer).unwrap_or(false));
    }
    assert_eq!(buffer.read_text().unwrap_or_default(), initial);
    assert!(!history.undo(&mut buffer).unwrap_or(false));
    for _ in 0..2500 {
        assert!(history.redo(&mut buffer).unwrap_or(false));
    }
    assert_eq!(buffer.read_text().unwrap_or_default(), reference);
}
