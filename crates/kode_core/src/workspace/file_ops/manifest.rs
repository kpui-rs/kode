// @author kongweiguang

//! Per-entry tree manifests and exact content/source comparison reports.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use super::super::identity::{FileIdentity, FileKind};

/// A complete tree snapshot with stable content evidence for every entry.
#[derive(Clone, Debug)]
pub(super) struct ContentVerification {
    size: u64,
    digest: u64,
    entries: Vec<EntryVerification>,
}

/// Relative path, native identity, and content digest for one tree entry.
#[derive(Clone, Debug)]
pub(super) struct EntryVerification {
    relative: PathBuf,
    identity: FileIdentity,
    digest: u64,
}

/// Exact missing, divergent, and unexpected paths from a manifest comparison.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct VerificationDiff {
    missing: Vec<PathBuf>,
    divergent: Vec<PathBuf>,
    unexpected: Vec<PathBuf>,
}

/// Selects destination-content or source-identity comparison semantics.
#[derive(Clone, Copy)]
enum Comparison {
    Content,
    Source,
}

impl ContentVerification {
    /// Builds a sorted manifest; sorting makes comparisons linear and deterministic.
    pub(super) fn new(size: u64, digest: u64, mut entries: Vec<EntryVerification>) -> Self {
        entries.sort_by(|left, right| left.relative.cmp(&right.relative));
        Self {
            size,
            digest,
            entries,
        }
    }

    /// Returns the root entry required by verified recursive removal.
    pub(super) fn root_entry(&self) -> Option<&EntryVerification> {
        self.entries
            .iter()
            .find(|entry| entry.relative.as_os_str().is_empty())
    }

    /// Returns the manifest's direct children without traversing the filesystem.
    pub(super) fn direct_children(&self, parent: &Path) -> Vec<&EntryVerification> {
        self.entries
            .iter()
            .filter(|entry| {
                !entry.relative.as_os_str().is_empty() && parent_of(&entry.relative) == parent
            })
            .collect()
    }

    /// Compares exact paths, entry kinds, counts, and content digests only.
    pub(super) fn compare_content(&self, actual: &Self) -> VerificationDiff {
        let mut diff = compare_entries(self, actual, Comparison::Content);
        if diff.is_empty() && (self.size != actual.size || self.digest != actual.digest) {
            diff.divergent.push(PathBuf::new());
        }
        diff
    }

    /// Compares content plus the stable native identity required before source deletion.
    pub(super) fn compare_source(&self, actual: &Self) -> VerificationDiff {
        compare_entries(self, actual, Comparison::Source)
    }

    /// Reports every expected entry missing when the root itself disappeared.
    pub(super) fn missing_tree(&self) -> VerificationDiff {
        VerificationDiff {
            missing: self
                .entries
                .iter()
                .map(|entry| entry.relative.clone())
                .collect(),
            divergent: Vec::new(),
            unexpected: Vec::new(),
        }
    }
}

impl PartialEq for ContentVerification {
    /// Copy publication ignores destination-specific timestamps and physical IDs.
    fn eq(&self, other: &Self) -> bool {
        self.compare_content(other).is_empty()
    }
}

impl Eq for ContentVerification {}

impl EntryVerification {
    /// Creates one manifest entry from captured native evidence.
    pub(super) fn new(relative: PathBuf, identity: FileIdentity, digest: u64) -> Self {
        Self {
            relative,
            identity,
            digest,
        }
    }

    /// Returns the path relative to the manifest root.
    pub(super) fn relative(&self) -> &Path {
        &self.relative
    }

    /// Returns the captured native entry kind.
    pub(super) fn kind(&self) -> FileKind {
        self.identity.kind()
    }

    /// Compares path, kind, and content digest without host-specific identity fields.
    fn content_matches(&self, other: &Self) -> bool {
        self.relative == other.relative
            && self.kind() == other.kind()
            && self.digest == other.digest
    }

    /// Compares content and the identity evidence safe for a source-deletion boundary.
    pub(super) fn source_matches(&self, other: &Self) -> bool {
        self.content_matches(other) && self.identity == other.identity
    }

    /// Rechecks directory ownership after our own child removals changed its timestamps.
    pub(super) fn directory_owner_matches(&self, other: &Self) -> bool {
        self.content_matches(other) && same_directory_owner(&self.identity, &other.identity)
    }
}

impl VerificationDiff {
    /// Reports one path whose identity changed while it was being captured.
    pub(super) fn one_divergent(path: PathBuf) -> Self {
        Self {
            missing: Vec::new(),
            divergent: vec![path],
            unexpected: Vec::new(),
        }
    }

    /// Returns whether the compared trees match exactly under the selected semantics.
    pub(super) fn is_empty(&self) -> bool {
        self.missing.is_empty() && self.divergent.is_empty() && self.unexpected.is_empty()
    }

    /// Returns whether content was replaced or an unmanifested entry appeared.
    pub(super) fn has_divergent_entries(&self) -> bool {
        !self.divergent.is_empty() || !self.unexpected.is_empty()
    }

    /// Formats every differing path for an explicit recovery outcome.
    pub(super) fn describe(&self) -> String {
        if self.is_empty() {
            return "no manifest differences".to_string();
        }
        format!(
            "missing={:?}; divergent={:?}; unexpected={:?}",
            self.missing, self.divergent, self.unexpected
        )
    }
}

/// Compares two sorted manifests in one linear pass.
fn compare_entries(
    expected: &ContentVerification,
    actual: &ContentVerification,
    comparison: Comparison,
) -> VerificationDiff {
    let mut diff = VerificationDiff::default();
    let (mut left, mut right) = (0, 0);
    while left < expected.entries.len() && right < actual.entries.len() {
        let expected_entry = &expected.entries[left];
        let actual_entry = &actual.entries[right];
        match expected_entry.relative.cmp(&actual_entry.relative) {
            Ordering::Less => {
                diff.missing.push(expected_entry.relative.clone());
                left += 1;
            }
            Ordering::Greater => {
                diff.unexpected.push(actual_entry.relative.clone());
                right += 1;
            }
            Ordering::Equal => {
                let matches = match comparison {
                    Comparison::Content => expected_entry.content_matches(actual_entry),
                    Comparison::Source => expected_entry.source_matches(actual_entry),
                };
                if !matches {
                    diff.divergent.push(expected_entry.relative.clone());
                }
                left += 1;
                right += 1;
            }
        }
    }
    diff.missing.extend(
        expected.entries[left..]
            .iter()
            .map(|entry| entry.relative.clone()),
    );
    diff.unexpected.extend(
        actual.entries[right..]
            .iter()
            .map(|entry| entry.relative.clone()),
    );
    diff
}

/// Returns the empty path for root children and the native parent otherwise.
fn parent_of(path: &Path) -> &Path {
    if path.as_os_str().is_empty() {
        Path::new("")
    } else {
        path.parent().unwrap_or_else(|| Path::new(""))
    }
}

/// Compares stable directory ownership while ignoring child-driven size and mtime changes.
fn same_directory_owner(expected: &FileIdentity, actual: &FileIdentity) -> bool {
    if expected.kind() != FileKind::Directory || actual.kind() != FileKind::Directory {
        return false;
    }
    match (expected.physical_id(), actual.physical_id()) {
        (Some(left), Some(right)) => left == right,
        (None, None) => match (expected.created(), actual.created()) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        },
        _ => false,
    }
}
