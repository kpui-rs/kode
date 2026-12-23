// @author kongweiguang
#![deny(unsafe_code)]

//! Full-text synchronization eligibility with fixed production defaults.

/// Maximum full-text size admitted to `didOpen` or `didChange`.
pub const MAX_SYNC_BYTES: usize = 4_194_304;
/// Maximum logical line count admitted to `didOpen` or `didChange`.
pub const MAX_SYNC_LINES: usize = 200_000;

/// Reason a document was refused for full-text LSP synchronization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SyncIneligibilityReason {
    /// The source has more UTF-8 bytes than the configured bound.
    ByteLimitExceeded {
        /// Observed source byte count.
        actual: usize,
        /// Maximum permitted source byte count.
        limit: usize,
    },
    /// The source has more logical lines than the configured bound.
    LineLimitExceeded {
        /// Observed line count.
        actual: usize,
        /// Maximum permitted line count.
        limit: usize,
    },
}

/// Result of the preflight gate applied before any full-text notification is emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SyncEligibility {
    /// The document is within both configured limits.
    Eligible {
        /// Exact UTF-8 source length.
        bytes: usize,
        /// Number of logical lines, including an empty final line after trailing LF.
        lines: usize,
    },
    /// The document exceeds at least one configured limit and must not be synchronized.
    Ineligible {
        /// The first limit that rejected the source.
        reason: SyncIneligibilityReason,
    },
}

/// Policy values for hosts that need a stricter bound than the production default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SyncEligibilityPolicy {
    max_bytes: usize,
    max_lines: usize,
}

impl SyncEligibilityPolicy {
    /// Creates a policy with explicit nonzero byte and line caps.
    #[must_use]
    pub const fn new(max_bytes: usize, max_lines: usize) -> Self {
        Self {
            max_bytes,
            max_lines,
        }
    }

    /// Returns the maximum admitted source byte count.
    #[must_use]
    pub const fn max_bytes(self) -> usize {
        self.max_bytes
    }

    /// Returns the maximum admitted logical line count.
    #[must_use]
    pub const fn max_lines(self) -> usize {
        self.max_lines
    }

    /// Checks source size before counting lines to keep rejected large inputs inexpensive.
    #[must_use]
    pub fn check(self, text: &str) -> SyncEligibility {
        if text.len() > self.max_bytes {
            return SyncEligibility::Ineligible {
                reason: SyncIneligibilityReason::ByteLimitExceeded {
                    actual: text.len(),
                    limit: self.max_bytes,
                },
            };
        }
        let lines = text.bytes().filter(|byte| *byte == b'\n').count() + 1;
        if lines > self.max_lines {
            return SyncEligibility::Ineligible {
                reason: SyncIneligibilityReason::LineLimitExceeded {
                    actual: lines,
                    limit: self.max_lines,
                },
            };
        }
        SyncEligibility::Eligible {
            bytes: text.len(),
            lines,
        }
    }
}

impl Default for SyncEligibilityPolicy {
    /// Uses the frozen 4 MiB and 200,000-line production synchronization caps.
    fn default() -> Self {
        Self::new(MAX_SYNC_BYTES, MAX_SYNC_LINES)
    }
}

impl SyncEligibility {
    /// Checks source text against the production defaults.
    #[must_use]
    pub fn check(text: &str) -> Self {
        SyncEligibilityPolicy::default().check(text)
    }

    /// Returns the structured rejection reason, or `None` when eligible.
    #[must_use]
    pub const fn reason(self) -> Option<SyncIneligibilityReason> {
        match self {
            Self::Eligible { .. } => None,
            Self::Ineligible { reason } => Some(reason),
        }
    }

    /// Reports whether an open or change notification may be sent.
    #[must_use]
    pub const fn is_eligible(self) -> bool {
        matches!(self, Self::Eligible { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Admits the exact default byte and line limits.
    #[test]
    fn admits_exact_byte_and_line_boundaries() {
        let line_breaks = MAX_SYNC_LINES - 1;
        let mut text = String::with_capacity(MAX_SYNC_BYTES);
        text.extend(std::iter::repeat_n('\n', line_breaks));
        text.extend(std::iter::repeat_n('x', MAX_SYNC_BYTES - line_breaks));
        assert_eq!(
            SyncEligibility::check(&text),
            SyncEligibility::Eligible {
                bytes: MAX_SYNC_BYTES,
                lines: MAX_SYNC_LINES,
            }
        );
    }

    /// Rejects a one-byte excess and a one-line excess with distinct reasons.
    #[test]
    fn rejects_byte_and_line_overflow() {
        let bytes = "x".repeat(MAX_SYNC_BYTES + 1);
        assert_eq!(
            SyncEligibility::check(&bytes),
            SyncEligibility::Ineligible {
                reason: SyncIneligibilityReason::ByteLimitExceeded {
                    actual: MAX_SYNC_BYTES + 1,
                    limit: MAX_SYNC_BYTES,
                },
            }
        );
        let lines = "\n".repeat(MAX_SYNC_LINES);
        assert_eq!(
            SyncEligibility::check(&lines),
            SyncEligibility::Ineligible {
                reason: SyncIneligibilityReason::LineLimitExceeded {
                    actual: MAX_SYNC_LINES + 1,
                    limit: MAX_SYNC_LINES,
                },
            }
        );
    }
}
