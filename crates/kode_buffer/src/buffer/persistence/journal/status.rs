// @author kongweiguang
#![deny(unsafe_code)]

//! Structured journal failures that survive conversion into `std::io::Error`.

use std::fmt;
use std::io;

/// Typed reason why a journal was rejected without being modified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JournalStatus {
    /// A `KODEJ02` journal requires an explicit migration decision.
    LegacyV2Detected,
    /// Fewer than the fixed header bytes were durable.
    IncompleteHeader,
    /// The magic does not identify a supported journal family.
    InvalidMagic,
    /// The encoded format version is not understood by this build.
    UnsupportedVersion(u16),
    /// Reserved header flags were set.
    UnsupportedFlags(u16),
    /// The independent header CRC32C did not match.
    HeaderChecksumMismatch,
    /// A fixed header field violated its frozen encoding.
    InvalidHeader,
    /// A record header violated its frozen encoding.
    InvalidRecord(&'static str),
    /// A transaction payload violated its frozen encoding.
    InvalidPayload(&'static str),
    /// The journal belongs to a different source fingerprint.
    SourceMismatch,
    /// A frame claimed more payload than the hard ceiling allows.
    FrameTooLarge { offset: u64, payload_len: u64 },
    /// Corruption is not confined to a disposable trailing group.
    InteriorCorruption {
        valid_prefix_end: u64,
        corrupt_offset: u64,
    },
    /// The next logical revision does not continue the committed history.
    RevisionMismatch { expected: u64, actual: u64 },
}

impl fmt::Display for JournalStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::LegacyV2Detected => {
                formatter.write_str("legacy KODEJ02 journal requires explicit migration")
            }
            Self::IncompleteHeader => formatter.write_str("recovery journal header is incomplete"),
            Self::InvalidMagic => formatter.write_str("recovery journal magic is not KODEJ03"),
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported recovery journal version {version}")
            }
            Self::UnsupportedFlags(flags) => {
                write!(formatter, "unsupported recovery journal flags {flags:#06x}")
            }
            Self::HeaderChecksumMismatch => {
                formatter.write_str("recovery journal header CRC32C mismatch")
            }
            Self::InvalidHeader => formatter.write_str("invalid recovery journal header field"),
            Self::InvalidRecord(message) => write!(formatter, "invalid journal record: {message}"),
            Self::InvalidPayload(message) => {
                write!(formatter, "invalid journal payload: {message}")
            }
            Self::SourceMismatch => {
                formatter.write_str("recovery journal source fingerprint does not match")
            }
            Self::FrameTooLarge {
                offset,
                payload_len,
            } => write!(
                formatter,
                "journal frame at {offset} claims {payload_len} payload bytes"
            ),
            Self::InteriorCorruption {
                valid_prefix_end,
                corrupt_offset,
            } => write!(
                formatter,
                "interior journal corruption at {corrupt_offset} after committed prefix {valid_prefix_end}"
            ),
            Self::RevisionMismatch { expected, actual } => write!(
                formatter,
                "journal revision mismatch: expected {expected}, found {actual}"
            ),
        }
    }
}

/// Error payload retained inside `io::Error` for structured downcasting.
#[derive(Debug)]
pub(crate) struct StatusError(pub(crate) JournalStatus);

impl fmt::Display for StatusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for StatusError {}

impl JournalStatus {
    /// Converts this status into an `InvalidData` I/O error without losing its type.
    pub(crate) fn into_io(self) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, StatusError(self))
    }
}

impl From<JournalStatus> for io::Error {
    fn from(status: JournalStatus) -> Self {
        status.into_io()
    }
}
