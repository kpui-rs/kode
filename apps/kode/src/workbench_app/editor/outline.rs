// @author kongweiguang
#![deny(unsafe_code)]

//! Lightweight outline projection that supports O(symbols) line shifts between deferred rebuilds.

use kode_editor::{LocalSymbolIndex, SymbolKind};

use super::EditDelta;

/// One declaration row exposed to the outline panel with a mutable physical line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutlineDeclaration {
    name: String,
    kind: SymbolKind,
    line: u64,
}

impl OutlineDeclaration {
    /// Returns the declaration identifier.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// Returns the declaration category.
    pub(crate) const fn kind(&self) -> SymbolKind {
        self.kind
    }

    /// Returns the zero-based physical source line.
    pub(crate) const fn line(&self) -> u64 {
        self.line
    }
}

/// Workbench-owned outline snapshot decoupled from `LocalSymbolIndex`'s immutable internals.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OutlineIndex {
    declarations: Vec<OutlineDeclaration>,
}

impl OutlineIndex {
    /// Copies declaration coordinates from a freshly built local symbol index.
    pub(crate) fn from_local(local: &LocalSymbolIndex) -> Self {
        let declarations = local
            .declarations()
            .iter()
            .map(|declaration| OutlineDeclaration {
                name: declaration.name().to_owned(),
                kind: declaration.kind(),
                line: declaration.line(),
            })
            .collect();
        Self { declarations }
    }

    /// Returns declarations in source order for the outline panel.
    pub(crate) fn declarations(&self) -> &[OutlineDeclaration] {
        &self.declarations
    }

    /// Shifts declarations after the edit while keeping overlapping rows stable until rebuild.
    pub(crate) fn shift_for_edit(&mut self, delta: &EditDelta) {
        let removed = delta.old_end_line.saturating_sub(delta.old_start_line);
        let shift = i128::from(delta.inserted_lines) - i128::from(removed);
        let max_line = delta.new_total_lines.saturating_sub(1);
        for declaration in &mut self.declarations {
            if declaration.line >= delta.old_end_line {
                let shifted = i128::from(declaration.line) + shift;
                let clamped = shifted.clamp(0, i128::from(max_line));
                declaration.line = clamped as u64;
            }
        }
    }
}
