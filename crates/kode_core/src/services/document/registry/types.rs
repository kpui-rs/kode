// @author kongweiguang
#![deny(unsafe_code)]

//! Strong identities and immutable views exposed by the document registry.

use std::fmt;
use std::path::PathBuf;

use kode_buffer::{BufferError, TextBuffer};

use crate::services::identity::DocumentId;

/// A tagged logical resource identity that never borrows a file's display namespace.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceKey {
    /// A canonical native file path, retained without Unicode conversion.
    File(PathBuf),
    /// A caller-scoped untitled document number.
    Untitled(u64),
    /// The built-in welcome document.
    Welcome,
    /// A read-only object from a repository.
    GitObject {
        /// Repository identity.
        repo_id: u64,
        /// Object identifier.
        oid: String,
        /// Logical path within the repository.
        path: PathBuf,
    },
    /// A comparison between two repository objects.
    Diff {
        /// Repository identity.
        repo_id: u64,
        /// Left object identifier.
        left: String,
        /// Right object identifier.
        right: String,
        /// Logical comparison path.
        path: PathBuf,
    },
    /// A typed preview of a logical path.
    Preview {
        /// Preview implementation kind.
        kind: String,
        /// Previewed logical path.
        path: PathBuf,
    },
    /// A recovered document stream.
    Recovery {
        /// Recovery stream identity.
        recovery_id: String,
    },
}

/// A stable registered resource identity, orthogonal to its editable document session.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceId(u64);

impl ResourceId {
    /// Creates a resource identity; zero remains the undefined sentinel.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the numeric identity.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns whether this identity is defined.
    #[must_use]
    pub const fn is_defined(self) -> bool {
        self.0 != 0
    }
}

/// One pane's view of a document; multiple views may share one document identity.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(u64);

impl ViewId {
    /// Creates a view identity; zero remains the undefined sentinel.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the numeric identity.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns whether this identity is defined.
    #[must_use]
    pub const fn is_defined(self) -> bool {
        self.0 != 0
    }
}

/// The authoritative buffer and logical identity registered for one resource.
#[derive(Debug)]
pub struct DocumentEntry {
    pub(super) resource_id: ResourceId,
    pub(super) document_id: DocumentId,
    pub(super) resource_key: ResourceKey,
    pub(super) display_path: String,
    pub(super) buffer: TextBuffer,
    pub(super) view_count: usize,
}

impl DocumentEntry {
    /// Returns the stable resource identity.
    #[must_use]
    pub const fn resource_id(&self) -> ResourceId {
        self.resource_id
    }

    /// Returns the authoritative editable document identity.
    #[must_use]
    pub const fn document_id(&self) -> DocumentId {
        self.document_id
    }

    /// Returns the tagged logical resource key.
    #[must_use]
    pub const fn resource_key(&self) -> &ResourceKey {
        &self.resource_key
    }

    /// Returns the user-facing label without using it as an identity key.
    #[must_use]
    pub fn display_path(&self) -> &str {
        &self.display_path
    }

    /// Returns the authoritative revisioned buffer.
    #[must_use]
    pub const fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    /// Mutates the authoritative buffer while its registry identity remains stable.
    pub fn buffer_mut(&mut self) -> &mut TextBuffer {
        &mut self.buffer
    }

    /// Returns the explicit number of views owning this document.
    #[must_use]
    pub const fn view_count(&self) -> usize {
        self.view_count
    }
}

/// A view-to-document ownership edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewEntry {
    view_id: ViewId,
    resource_id: ResourceId,
    document_id: DocumentId,
}

impl ViewEntry {
    /// Creates one ownership edge inside the registry.
    pub(super) const fn new(
        view_id: ViewId,
        resource_id: ResourceId,
        document_id: DocumentId,
    ) -> Self {
        Self {
            view_id,
            resource_id,
            document_id,
        }
    }

    /// Returns the view identity.
    #[must_use]
    pub const fn view_id(&self) -> ViewId {
        self.view_id
    }

    /// Returns the viewed resource identity.
    #[must_use]
    pub const fn resource_id(&self) -> ResourceId {
        self.resource_id
    }

    /// Returns the shared document identity.
    #[must_use]
    pub const fn document_id(&self) -> DocumentId {
        self.document_id
    }
}

/// The result of opening or focusing one resource view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenDocument {
    view_id: ViewId,
    resource_id: ResourceId,
    document_id: DocumentId,
    created: bool,
}

impl OpenDocument {
    /// Creates an open result inside the registry.
    pub(super) const fn new(
        view_id: ViewId,
        resource_id: ResourceId,
        document_id: DocumentId,
        created: bool,
    ) -> Self {
        Self {
            view_id,
            resource_id,
            document_id,
            created,
        }
    }

    /// Returns the opened or focused view.
    #[must_use]
    pub const fn view_id(&self) -> ViewId {
        self.view_id
    }

    /// Returns the stable resource identity.
    #[must_use]
    pub const fn resource_id(&self) -> ResourceId {
        self.resource_id
    }

    /// Returns the shared document identity.
    #[must_use]
    pub const fn document_id(&self) -> DocumentId {
        self.document_id
    }

    /// Returns `true` only when a new buffer was registered.
    #[must_use]
    pub const fn was_created(&self) -> bool {
        self.created
    }
}

/// A rejected registry operation that leaves existing entries intact.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentRegistryError {
    /// Path canonicalization failed.
    Io(String),
    /// The buffer rejected construction or recovery.
    Buffer(BufferError),
    /// The resource identity is unknown.
    UnknownResource(ResourceId),
    /// The document identity is unknown.
    UnknownDocument(DocumentId),
    /// The view identity is unknown.
    UnknownView(ViewId),
    /// Another resource already owns the requested key.
    DuplicateResource(ResourceKey),
    /// The operation would mix different registry identities.
    IdentityMismatch,
    /// An identity allocator reached its non-zero limit.
    IdExhausted,
    /// The supplied logical resource is invalid for this operation.
    InvalidResource,
}

impl fmt::Display for DocumentRegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(formatter, "document path failed: {message}"),
            Self::Buffer(error) => write!(formatter, "document buffer failed: {error}"),
            Self::UnknownResource(id) => write!(formatter, "unknown resource {}", id.raw()),
            Self::UnknownDocument(id) => write!(formatter, "unknown document {}", id.raw()),
            Self::UnknownView(id) => write!(formatter, "unknown view {}", id.raw()),
            Self::DuplicateResource(key) => write!(formatter, "duplicate resource key: {key:?}"),
            Self::IdentityMismatch => formatter.write_str("document registry identity mismatch"),
            Self::IdExhausted => formatter.write_str("document identity allocator exhausted"),
            Self::InvalidResource => formatter.write_str("invalid logical resource"),
        }
    }
}

impl std::error::Error for DocumentRegistryError {}

impl From<BufferError> for DocumentRegistryError {
    fn from(error: BufferError) -> Self {
        Self::Buffer(error)
    }
}
