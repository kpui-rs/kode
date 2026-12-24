// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded encoding of one logical edit transaction payload.

use std::io::{self, Read};

#[cfg(test)]
use super::status::JournalStatus;
use crate::Edit;

use super::budget::validate_edit_count;

const EDIT_FIXED_BYTES: usize = 20;

/// An allocation-free reader for the canonical delta wire representation.
pub(super) struct DeltaPayloadReader<'a> {
    edits: &'a [Edit],
    edit_index: usize,
    stage: u8,
    offset: usize,
    count: [u8; 4],
}

impl<'a> DeltaPayloadReader<'a> {
    pub(super) fn new(edits: &'a [Edit]) -> io::Result<Self> {
        validate_edit_count(edits.len())
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        let count = u32::try_from(edits.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many edits"))?;
        Ok(Self {
            edits,
            edit_index: 0,
            stage: 0,
            offset: 0,
            count: count.to_le_bytes(),
        })
    }

    /// Encodes one edit header without retaining a complete transaction payload.
    fn header(&self) -> io::Result<[u8; EDIT_FIXED_BYTES]> {
        let edit = self.edits.get(self.edit_index).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "edit index out of bounds")
        })?;
        let length = u32::try_from(edit.replacement().len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "edit exceeds 4 GiB"))?;
        let mut header = [0_u8; EDIT_FIXED_BYTES];
        header[..8].copy_from_slice(&edit.start().0.to_le_bytes());
        header[8..16].copy_from_slice(&edit.end().0.to_le_bytes());
        header[16..].copy_from_slice(&length.to_le_bytes());
        Ok(header)
    }
}

impl Read for DeltaPayloadReader<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let mut written = 0;
        while written < output.len() {
            match self.stage {
                0 => {
                    let count = self.count.len() - self.offset;
                    let amount = count.min(output.len() - written);
                    output[written..written + amount]
                        .copy_from_slice(&self.count[self.offset..self.offset + amount]);
                    self.offset += amount;
                    written += amount;
                    if self.offset == self.count.len() {
                        self.stage = 1;
                        self.offset = 0;
                    }
                }
                1 if self.edit_index == self.edits.len() => {
                    self.stage = 3;
                }
                1 => {
                    let header = self.header()?;
                    let amount = (EDIT_FIXED_BYTES - self.offset).min(output.len() - written);
                    output[written..written + amount]
                        .copy_from_slice(&header[self.offset..self.offset + amount]);
                    self.offset += amount;
                    written += amount;
                    if self.offset == EDIT_FIXED_BYTES {
                        self.stage = 2;
                        self.offset = 0;
                    }
                }
                2 => {
                    let bytes = self.edits[self.edit_index].replacement().as_bytes();
                    let amount = (bytes.len() - self.offset).min(output.len() - written);
                    output[written..written + amount]
                        .copy_from_slice(&bytes[self.offset..self.offset + amount]);
                    self.offset += amount;
                    written += amount;
                    if self.offset == bytes.len() {
                        self.edit_index += 1;
                        self.stage = 1;
                        self.offset = 0;
                    }
                }
                _ => break,
            }
        }
        Ok(written)
    }
}

/// Encodes `operation_count` followed by fixed edit headers and UTF-8 bytes.
#[cfg(test)]
pub(super) fn encode_delta_payload(edits: &[Edit]) -> Result<Vec<u8>, JournalStatus> {
    validate_edit_count(edits.len())
        .map_err(|_| JournalStatus::InvalidPayload("transaction exceeds recovery budget"))?;
    let count = u32::try_from(edits.len())
        .map_err(|_| JournalStatus::InvalidPayload("too many edits in one transaction"))?;
    let mut reserve = 4_usize;
    for edit in edits {
        reserve = reserve
            .checked_add(EDIT_FIXED_BYTES)
            .and_then(|total| total.checked_add(edit.replacement().len()))
            .ok_or(JournalStatus::InvalidPayload("transaction size overflow"))?;
    }
    let mut payload = Vec::new();
    payload
        .try_reserve(reserve)
        .map_err(|_| JournalStatus::InvalidPayload("transaction allocation failed"))?;
    payload.extend_from_slice(&count.to_le_bytes());
    for edit in edits {
        let inserted = edit.replacement().as_bytes();
        let length = u32::try_from(inserted.len())
            .map_err(|_| JournalStatus::InvalidPayload("one edit exceeds 4 GiB"))?;
        payload.extend_from_slice(&edit.start().0.to_le_bytes());
        payload.extend_from_slice(&edit.end().0.to_le_bytes());
        payload.extend_from_slice(&length.to_le_bytes());
        payload.extend_from_slice(inserted);
    }
    Ok(payload)
}
