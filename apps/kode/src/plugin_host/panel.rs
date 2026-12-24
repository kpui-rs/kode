// @author kongweiguang

//! Trusted panel slots created only after the KPUI `SpecChunk v1` validator succeeds.

use kpui::ext::{CapabilityPolicy, PluginSession, SpecValidationError, ValidatedSpecChunk};
use kpui::types::Revision;

use super::error::PluginHostError;

/// One host-owned extension panel backed by a fully validated immutable frame.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginPanelSlot {
    slot_id: u64,
    generation: u32,
    committed_revision: u64,
    encoded_bytes: usize,
    frame: ValidatedSpecChunk,
}

impl PluginPanelSlot {
    /// Returns the numeric panel slot key owned by this extension.
    #[must_use]
    pub const fn slot_id(&self) -> u64 {
        self.slot_id
    }

    /// Returns the runtime generation that produced the accepted frame.
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.generation
    }

    /// Returns the new revision committed by the validated frame.
    #[must_use]
    pub const fn committed_revision(&self) -> u64 {
        self.committed_revision
    }

    /// Returns the encoded frame size retained for memory quota accounting.
    #[must_use]
    pub const fn encoded_bytes(&self) -> usize {
        self.encoded_bytes
    }

    /// Returns the trusted KPUI frame; callers cannot construct this token directly.
    #[must_use]
    pub const fn frame(&self) -> &ValidatedSpecChunk {
        &self.frame
    }

    /// Creates a panel slot from a trusted KPUI token and its exact wire size.
    pub(super) fn new(slot_id: u64, encoded_bytes: usize, frame: ValidatedSpecChunk) -> Self {
        Self {
            slot_id,
            generation: frame.header().plugin_generation,
            committed_revision: frame.header().new_revision.get(),
            encoded_bytes,
            frame,
        }
    }
}

/// Calls KPUI's non-bypassable validator with the current session and host policy.
pub(super) fn validate_panel(
    bytes: &[u8],
    generation: u32,
    committed_revision: u64,
    policy: CapabilityPolicy,
) -> Result<ValidatedSpecChunk, PluginHostError> {
    let session = PluginSession::new(generation, Revision(committed_revision));
    kpui::ext::validate_spec_chunk(bytes, &session, &policy)
        .map_err(|error: SpecValidationError| PluginHostError::PanelValidation(error))
}
