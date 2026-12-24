// @author kongweiguang
#![deny(unsafe_code)]

//! Shared transaction admission limits for WAL writing and replay.

use crate::Edit;

/// Maximum edits accepted in one logical transaction.
pub(crate) const MAX_TRANSACTION_EDITS: usize = 524_288;
/// Maximum in-memory replay metadata bytes for one transaction.
pub(crate) const MAX_TRANSACTION_METADATA_BYTES: usize = 16 * 1024 * 1024;
/// Fixed in-memory replay metadata width; checked against `EditSpan` in replay.
pub(crate) const EDIT_METADATA_BYTES: usize = 32;

/// Validates one edit count and returns the shared replay metadata charge.
pub(crate) fn validate_edit_count(count: usize) -> Result<usize, &'static str> {
    if count > MAX_TRANSACTION_EDITS {
        return Err("transaction edit count exceeds the recovery ceiling");
    }
    let metadata = count
        .checked_mul(EDIT_METADATA_BYTES)
        .ok_or("transaction metadata size overflow")?;
    if metadata > MAX_TRANSACTION_METADATA_BYTES {
        return Err("transaction metadata exceeds the recovery ceiling");
    }
    Ok(metadata)
}

/// Validates a transaction before it is admitted or written to recovery storage.
pub(crate) fn validate_transaction_edits(edits: &[Edit]) -> Result<usize, &'static str> {
    validate_edit_count(edits.len())
}
