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

crate::macros::impl_u64_id!(
    ResourceId,
    "Creates a resource identity; zero remains the undefined sentinel.",
    "Returns the numeric identity.",
    "Returns whether this identity is defined."
);

/// One pane's view of a document; multiple views may share one document identity.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(u64);

crate::macros::impl_u64_id!(
    ViewId,
    "Creates a view identity; zero remains the undefined sentinel.",
    "Returns the numeric identity.",
    "Returns whether this identity is defined."
);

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

crate::macros::impl_getters!(DocumentEntry {
    /// Returns the stable resource identity.
    const copy resource_id -> ResourceId => resource_id;
    /// Returns the authoritative editable document identity.
    const copy document_id -> DocumentId => document_id;
    /// Returns the tagged logical resource key.
    const ref resource_key -> ResourceKey => resource_key;
    /// Returns the user-facing label without using it as an identity key.
    deref display_path -> &str => display_path;
    /// Returns the authoritative revisioned buffer.
    const ref buffer -> TextBuffer => buffer;
    /// Returns the explicit number of views owning this document.
    const copy view_count -> usize => view_count;
});

impl DocumentEntry {
    /// Mutates the authoritative buffer while its registry identity remains stable.
    pub fn buffer_mut(&mut self) -> &mut TextBuffer {
        &mut self.buffer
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
}

crate::macros::impl_getters!(ViewEntry {
    /// Returns the view identity.
    const copy view_id -> ViewId => view_id;
    /// Returns the viewed resource identity.
    const copy resource_id -> ResourceId => resource_id;
    /// Returns the shared document identity.
    const copy document_id -> DocumentId => document_id;
});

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
}

crate::macros::impl_getters!(OpenDocument {
    /// Returns the opened or focused view.
    const copy view_id -> ViewId => view_id;
    /// Returns the stable resource identity.
    const copy resource_id -> ResourceId => resource_id;
    /// Returns the shared document identity.
    const copy document_id -> DocumentId => document_id;
    /// Returns `true` only when a new buffer was registered.
    const copy was_created -> bool => created;
});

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
