// @author kongweiguang
#![deny(unsafe_code)]

//! Stable identifiers shared by the host service contracts.

use core::fmt;

/// A persistent document identity used by snapshots, edits, and diagnostics.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentId(u64);

impl DocumentId {
    /// Creates a document identity from its persistent numeric value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the persistent numeric value.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// An owner identity used to scope registrations and revoke them together.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OwnerId(u64);

impl OwnerId {
    /// Creates an owner identity from its host-assigned numeric value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the host-assigned numeric value.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// A stable idempotency key for one grouped edit request.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(u128);

impl RequestId {
    /// Creates a request identity from its caller-assigned value.
    #[must_use]
    pub const fn new(value: u128) -> Self {
        Self(value)
    }

    /// Returns the caller-assigned value.
    #[must_use]
    pub const fn raw(self) -> u128 {
        self.0
    }
}

/// A stable extension identity that is safe to include in redacted audit records.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExtensionId(u64);

impl ExtensionId {
    /// Creates an extension identity from its host-assigned numeric value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the host-assigned numeric value.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// A namespaced command identity such as `editor.save`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(String);

impl CommandId {
    /// Creates a command identity; registry insertion validates namespace ownership.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the complete namespaced command identity.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the namespace prefix before the final command segment.
    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        self.0.rsplit_once('.').map(|(namespace, _)| namespace)
    }
}

impl fmt::Display for CommandId {
    /// Formats the stable command key without changing its namespace spelling.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
