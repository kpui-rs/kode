// @author kongweiguang

//! Typed failures produced by the search kernel.

use crate::BufferError;

/// A search failure with explicit detail for limits absent from the legacy buffer error enum.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchError {
    /// A document, revision, cancellation, or pattern operation failed.
    Buffer(BufferError),
    /// Exact regular-expression search was requested above its whole-document budget.
    RegexSizeLimitExceeded {
        /// Logical UTF-8 document size in bytes.
        document_bytes: u64,
        /// Maximum logical UTF-8 document size in bytes.
        limit: u64,
    },
}

impl SearchError {
    /// Converts to the legacy error type without ever returning partial matches.
    ///
    /// The legacy enum has no size-limit variant, so its bounded-queue error is the
    /// compatibility representation. New callers should retain this typed error instead.
    #[must_use]
    pub(crate) fn into_buffer_error(self) -> BufferError {
        match self {
            Self::Buffer(error) => error,
            Self::RegexSizeLimitExceeded { .. } => BufferError::QueueFull,
        }
    }
}

impl From<BufferError> for SearchError {
    /// Wraps a buffer failure without losing its original typed value.
    fn from(error: BufferError) -> Self {
        Self::Buffer(error)
    }
}

impl std::fmt::Display for SearchError {
    /// Formats the failure with explicit size-limit details when present.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Buffer(error) => std::fmt::Display::fmt(error, formatter),
            Self::RegexSizeLimitExceeded {
                document_bytes,
                limit,
            } => write!(
                formatter,
                "exact regex search requires at most {limit} UTF-8 bytes; document has {document_bytes}"
            ),
        }
    }
}

impl std::error::Error for SearchError {
    /// Exposes the wrapped buffer error as the source when one exists.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Buffer(error) => Some(error),
            Self::RegexSizeLimitExceeded { .. } => None,
        }
    }
}
