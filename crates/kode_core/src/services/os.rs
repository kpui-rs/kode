// @author kongweiguang
#![deny(unsafe_code)]

//! Safe Kode service wrappers around the single KPUI operating-system boundary.
//! The final application selects the native backend through its KPUI feature union.

use std::path::Path;

/// Generates 128 bits of recovery entropy directly from the KPUI OS random primitive.
pub fn generate_recovery_entropy() -> Result<[u8; 16], kpui::RandomError> {
    let mut entropy = [0_u8; 16];
    kpui::fill_os_random_bytes(&mut entropy)?;
    Ok(entropy)
}

/// Moves one path through the KPUI native trash primitive without a fallback delete.
pub fn trash_path(path: &Path) -> kpui::TrashOutcome {
    kpui::move_to_trash(path)
}
