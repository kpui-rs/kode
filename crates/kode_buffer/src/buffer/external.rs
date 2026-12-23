// @author kongweiguang

//! External file identity checks and clean-buffer reloads.

use crate::BufferError;
use crate::buffer::mmap_win32;
use crate::buffer::{BufferIoResult, ExternalChange, TextBuffer};

impl TextBuffer {
    /// Reloads a clean buffer on external replacement and preserves dirty conflicts.
    pub fn check_external_change(&mut self) -> BufferIoResult<ExternalChange> {
        let Some(path) = self.metadata.path.clone() else {
            return Ok(ExternalChange::Unchanged);
        };
        if self.remap_pending {
            return Err(BufferError::IoFailure);
        }
        if self.external_fingerprint.is_none() {
            if path.exists() {
                let disk = mmap_win32::fingerprint(&path).map_err(|_| BufferError::IoFailure)?;
                return Ok(ExternalChange::Conflict { disk });
            }
            return Ok(ExternalChange::Unchanged);
        }
        let disk = mmap_win32::fingerprint(&path).map_err(|_| BufferError::IoFailure)?;
        if self.external_fingerprint == Some(disk) {
            return Ok(ExternalChange::Unchanged);
        }
        if self.dirty {
            return Ok(ExternalChange::Conflict { disk });
        }
        let next_revision = self.revision.next().ok_or(BufferError::RevisionExhausted)?;
        let next_generation = self
            .source_generation
            .next()
            .ok_or(BufferError::RevisionExhausted)?;
        let mut reloaded = Self::open_with_id(&path, self.id)?;
        reloaded.revision = next_revision;
        reloaded.saved_revision = next_revision;
        reloaded.queued_revision = next_revision;
        reloaded.durable_revision = next_revision;
        reloaded.source_generation = next_generation;
        *self = reloaded;
        Ok(ExternalChange::Reloaded {
            revision: next_revision,
        })
    }
}
