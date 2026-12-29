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
