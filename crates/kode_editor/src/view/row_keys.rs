// @author kongweiguang

//! Sparse stable logical-line identities and non-index-derived visual row keys.

use kpui::types::RowKey;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Debug, PartialEq, Eq)]
struct LineIdentity {
    physical_line: u64,
    identity: u64,
    signature: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VisualIdentity {
    line_identity: u64,
    wrap_segment: u64,
    key: RowKey,
}

#[derive(Debug)]
pub(super) struct RowKeyRegistry {
    lines: Vec<LineIdentity>,
    visual_rows: Vec<VisualIdentity>,
    next_identity: u64,
    next_key: u64,
}

pub(super) type SharedRowKeyRegistry = Arc<Mutex<RowKeyRegistry>>;

impl RowKeyRegistry {
    /// Creates a sparse registry with monotonic identities independent of screen coordinates.
    pub(super) fn new() -> Self {
        Self {
            lines: Vec::new(),
            visual_rows: Vec::new(),
            next_identity: 1,
            next_key: 1,
        }
    }

    /// Reports whether a logical line already has a stable source fingerprint.
    pub(super) fn has_signature(&self, physical_line: u64) -> bool {
        self.lines
            .iter()
            .any(|line| line.physical_line == physical_line && line.signature.is_some())
    }

    /// Returns or creates the stable key for one logical line and soft-wrap segment.
    pub(super) fn key_for(
        &mut self,
        physical_line: u64,
        wrap_segment: u64,
        signature: Option<u64>,
    ) -> Option<RowKey> {
        let identity = if let Some(line) = self
            .lines
            .iter_mut()
            .find(|line| line.physical_line == physical_line)
        {
            if signature.is_some() {
                line.signature = signature;
            }
            line.identity
        } else {
            let identity = self.allocate_identity()?;
            self.lines.push(LineIdentity {
                physical_line,
                identity,
                signature,
            });
            self.lines.sort_by_key(|line| line.physical_line);
            identity
        };
        if let Some(row) = self
            .visual_rows
            .iter()
            .find(|row| row.line_identity == identity && row.wrap_segment == wrap_segment)
        {
            return Some(row.key);
        }
        let key = RowKey::new(self.next_key)?;
        self.next_key = self.next_key.checked_add(1)?;
        self.visual_rows.push(VisualIdentity {
            line_identity: identity,
            wrap_segment,
            key,
        });
        Some(key)
    }

    /// Resolves a persistent row key to its current logical line and wrap segment.
    pub(super) fn position_for(&self, key: RowKey) -> Option<(u64, u64)> {
        let row = self.visual_rows.iter().find(|row| row.key == key)?;
        let line = self
            .lines
            .iter()
            .find(|line| line.identity == row.line_identity)?;
        Some((line.physical_line, row.wrap_segment))
    }

    /// Reassigns tracked line identities after a verified physical-line splice.
    pub(super) fn apply_splice(&mut self, old_start: u64, old_end: u64, inserted_lines: u64) {
        let delta = i128::from(inserted_lines) - i128::from(old_end.saturating_sub(old_start));
        self.lines.retain_mut(|line| {
            if (old_start..old_end).contains(&line.physical_line) {
                return false;
            }
            if line.physical_line >= old_end {
                line.physical_line = shift_line(line.physical_line, delta);
            }
            true
        });
        self.visual_rows.retain(|row| {
            self.lines
                .iter()
                .any(|line| line.identity == row.line_identity)
        });
        self.lines.sort_by_key(|line| line.physical_line);
    }

    /// Recovers sparse identities across a revision using stored line fingerprints and line-count delta.
    pub(super) fn reconcile_document(
        &mut self,
        old_line_count: u64,
        new_line_count: u64,
        mut fingerprint: impl FnMut(u64) -> Option<u64>,
    ) {
        let delta = i128::from(new_line_count) - i128::from(old_line_count);
        for line in &mut self.lines {
            let old = line.physical_line;
            let shifted = shift_line(old, delta);
            if let Some(signature) = line.signature {
                let old_matches = old < new_line_count && fingerprint(old) == Some(signature);
                let shifted_matches =
                    shifted < new_line_count && fingerprint(shifted) == Some(signature);
                if shifted_matches && !old_matches {
                    line.physical_line = shifted;
                    line.signature = Some(signature);
                } else if old_matches {
                    line.signature = Some(signature);
                } else if shifted < new_line_count && old >= new_line_count {
                    line.physical_line = shifted;
                } else {
                    line.physical_line = old.min(new_line_count.saturating_sub(1));
                    line.signature = fingerprint(line.physical_line);
                }
            } else {
                line.physical_line = old.min(new_line_count.saturating_sub(1));
            }
        }
        self.lines.sort_by_key(|line| line.physical_line);
        self.lines
            .dedup_by(|left, right| left.physical_line == right.physical_line);
        self.visual_rows.retain(|row| {
            self.lines
                .iter()
                .any(|line| line.identity == row.line_identity)
        });
    }

    fn allocate_identity(&mut self) -> Option<u64> {
        let identity = self.next_identity;
        self.next_identity = self.next_identity.checked_add(1)?;
        Some(identity)
    }
}

/// Locks row identity state while recovering from a previously poisoned user callback.
pub(super) fn lock_registry(registry: &SharedRowKeyRegistry) -> MutexGuard<'_, RowKeyRegistry> {
    registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn shift_line(line: u64, delta: i128) -> u64 {
    i128::from(line)
        .saturating_add(delta)
        .clamp(0, i128::from(u64::MAX)) as u64
}
