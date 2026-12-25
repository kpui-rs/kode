// @author kongweiguang
#![deny(unsafe_code)]

//! Keymap conflict detection for exact duplicates and multi-stroke chord prefixes.

use super::catalog::ResolvedKeyBinding;
use super::{KeySequence, TargetOsProfile};

/// Classification of a binding collision inside one effective keymap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeymapConflictKind {
    /// Two active bindings share the exact normalized sequence with compatible `when` clauses.
    ExactDuplicate,
    /// One binding's sequence is a strict prefix of another binding's chord (e.g. `ctrl+k` vs `ctrl+k ctrl+p`).
    ChordPrefix,
}

/// Structured conflict entry returned for diagnostics and keymap settings UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeymapConflict {
    /// Collision category.
    pub kind: KeymapConflictKind,
    /// First command id in deterministic declaration order.
    pub left_command: String,
    /// Second command id in deterministic declaration order.
    pub right_command: String,
    /// Normalized display label of the left sequence.
    pub left_sequence: String,
    /// Normalized display label of the right sequence.
    pub right_sequence: String,
}

/// Detects duplicate sequences and chord-prefix shadows inside `bindings`.
///
/// Bindings whose `when` strings are exact negations (`foo` vs `!foo`) or that explicitly
/// declare `yields_to` for the opposing command are suppressed so intentional context splits
/// and chord-wait prefixes stay warning-free.
#[must_use]
pub fn detect_conflicts(
    bindings: &[ResolvedKeyBinding],
    target: TargetOsProfile,
) -> Vec<KeymapConflict> {
    let mut conflicts = Vec::new();
    for (left_idx, left) in bindings.iter().enumerate() {
        let left_seq = left.sequence().resolve_for_target(target);
        for right in &bindings[left_idx + 1..] {
            let right_seq = right.sequence().resolve_for_target(target);
            if left.command() == right.command() && left_seq == right_seq {
                continue;
            }
            if is_yielded(left, right) || is_explicitly_disjoint(left.when_source(), right.when_source())
            {
                continue;
            }
            if left_seq == right_seq {
                conflicts.push(KeymapConflict {
                    kind: KeymapConflictKind::ExactDuplicate,
                    left_command: left.command().to_owned(),
                    right_command: right.command().to_owned(),
                    left_sequence: left_seq.to_string(),
                    right_sequence: right_seq.to_string(),
                });
            } else if is_strict_prefix(&left_seq, &right_seq)
                || is_strict_prefix(&right_seq, &left_seq)
            {
                conflicts.push(KeymapConflict {
                    kind: KeymapConflictKind::ChordPrefix,
                    left_command: left.command().to_owned(),
                    right_command: right.command().to_owned(),
                    left_sequence: left_seq.to_string(),
                    right_sequence: right_seq.to_string(),
                });
            }
        }
    }
    conflicts
}

/// Returns true when either binding explicitly yields precedence to the other command.
fn is_yielded(left: &ResolvedKeyBinding, right: &ResolvedKeyBinding) -> bool {
    left.yields_to().iter().any(|cmd| cmd == right.command())
        || right.yields_to().iter().any(|cmd| cmd == left.command())
}

/// Returns true when `short` matches the leading strokes of a strictly longer `long` chord.
pub(crate) fn is_strict_prefix(short: &KeySequence, long: &KeySequence) -> bool {
    let s = short.strokes();
    let l = long.strokes();
    s.len() < l.len() && l.starts_with(s)
}

/// Conservative check for exact boolean negation pairs (`foo` vs `!foo`).
fn is_explicitly_disjoint(left: &str, right: &str) -> bool {
    let l = left.trim();
    let r = right.trim();
    if l.is_empty() || r.is_empty() {
        return false;
    }
    l.strip_prefix('!')
        .is_some_and(|inner| inner.trim() == r)
        || r.strip_prefix('!')
            .is_some_and(|inner| inner.trim() == l)
}
