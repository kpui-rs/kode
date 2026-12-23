// @author kongweiguang

//! Byte-accurate local navigation records shared by outline and reference indexing.

use std::collections::BTreeMap;

/// Checked half-open UTF-8 byte span used by local navigation results.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteSpan {
    start: u64,
    end: u64,
}

impl ByteSpan {
    /// Creates a non-empty forward span.
    #[must_use]
    pub const fn new(start: u64, end: u64) -> Option<Self> {
        if start < end {
            Some(Self { start, end })
        } else {
            None
        }
    }

    /// Returns the inclusive start byte.
    #[must_use]
    pub const fn start(self) -> u64 {
        self.start
    }

    /// Returns the exclusive end byte.
    #[must_use]
    pub const fn end(self) -> u64 {
        self.end
    }

    /// Returns the byte width of this span.
    #[must_use]
    pub const fn len(self) -> u64 {
        self.end - self.start
    }

    /// Reports whether this span has zero width.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Reports whether a byte offset lies inside this span.
    #[must_use]
    pub const fn contains(self, offset: u64) -> bool {
        self.start <= offset && offset < self.end
    }
}

/// Local declaration category for outline and navigation results.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    /// Function or method declaration.
    Function,
    /// Struct declaration.
    Struct,
    /// Enum declaration.
    Enum,
    /// Trait declaration.
    Trait,
    /// Impl block or implementation declaration.
    Impl,
    /// Class declaration.
    Class,
    /// Interface declaration.
    Interface,
    /// Type alias declaration.
    TypeAlias,
    /// Constant declaration.
    Constant,
    /// Variable declaration.
    Variable,
}

/// One local outline target with a line number and exact identifier range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationTarget {
    name: String,
    kind: SymbolKind,
    range: ByteSpan,
    line: u64,
}

impl NavigationTarget {
    /// Creates a declaration target from checked source coordinates.
    #[must_use]
    pub const fn new(name: String, kind: SymbolKind, range: ByteSpan, line: u64) -> Self {
        Self {
            name,
            kind,
            range,
            line,
        }
    }

    /// Returns the declaration name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the local declaration kind.
    #[must_use]
    pub const fn kind(&self) -> SymbolKind {
        self.kind
    }

    /// Returns the identifier's exact byte range.
    #[must_use]
    pub const fn range(&self) -> ByteSpan {
        self.range
    }

    /// Returns the zero-based physical source line.
    #[must_use]
    pub const fn line(&self) -> u64 {
        self.line
    }
}

/// One best-effort occurrence of a locally declared identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReferenceCandidate {
    range: ByteSpan,
    declaration: bool,
}

impl ReferenceCandidate {
    /// Creates a reference candidate and records whether it is the declaration itself.
    #[must_use]
    pub const fn new(range: ByteSpan, declaration: bool) -> Self {
        Self { range, declaration }
    }

    /// Returns the identifier range.
    #[must_use]
    pub const fn range(self) -> ByteSpan {
        self.range
    }

    /// Reports whether the occurrence is the declaration itself.
    #[must_use]
    pub const fn is_declaration(self) -> bool {
        self.declaration
    }
}

/// Deterministic local declaration and candidate-reference snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NavigationIndex {
    targets: Vec<NavigationTarget>,
    references: BTreeMap<String, Vec<ReferenceCandidate>>,
}

impl NavigationIndex {
    /// Creates an empty navigation snapshot.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns declaration targets in source order.
    #[must_use]
    pub fn targets(&self) -> &[NavigationTarget] {
        &self.targets
    }

    /// Returns code-only candidate references for one declared name.
    #[must_use]
    pub fn references(&self, name: &str) -> &[ReferenceCandidate] {
        self.references.get(name).map_or(&[], Vec::as_slice)
    }

    /// Finds the narrowest outline target containing the requested byte.
    #[must_use]
    pub fn target_at(&self, offset: u64) -> Option<&NavigationTarget> {
        self.targets
            .iter()
            .filter(|target| target.range.contains(offset))
            .min_by_key(|target| target.range.len())
    }

    /// Adds one declaration and its initial reference record in source order.
    pub(crate) fn push_target(&mut self, target: NavigationTarget) {
        let name = target.name.clone();
        let range = target.range;
        self.targets.push(target);
        self.references
            .entry(name)
            .or_default()
            .push(ReferenceCandidate::new(range, true));
    }

    /// Adds a non-declaration candidate only when a local declaration of the name exists.
    pub(crate) fn push_reference(&mut self, name: &str, range: ByteSpan) {
        if let Some(candidates) = self.references.get_mut(name) {
            candidates.push(ReferenceCandidate::new(range, false));
        }
    }
}
