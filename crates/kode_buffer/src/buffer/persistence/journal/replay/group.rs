// @author kongweiguang
#![deny(unsafe_code)]

//! A bounded reader over the payload frames of one committed logical group.

use std::fs::File;
use std::io::{self, Read};

use super::super::frame::{
    RECORD_HEADER_BYTES, RecordHeader, TX_END, TX_START, decode_record_header, frame_end,
    payload_crc, read_exact_at,
};
use super::super::{invalid_data, status::JournalStatus};

/// Final physical position and next sequence after a fully drained group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GroupReceipt {
    pub(crate) end: u64,
    pub(crate) next_sequence: u64,
}

/// Reads at most one physical payload (at most 1 MiB) at a time.
#[derive(Debug)]
pub(crate) struct GroupReader<'a> {
    file: &'a File,
    limit: u64,
    position: u64,
    expected_sequence: u64,
    header: RecordHeader,
    raw_header: [u8; RECORD_HEADER_BYTES],
    payload: Vec<u8>,
    payload_at: usize,
    payload_loaded: bool,
    finished: bool,
    end: u64,
}

impl<'a> GroupReader<'a> {
    /// Opens a group at its first frame without reading its payload yet.
    pub(crate) fn new(
        file: &'a File,
        limit: u64,
        position: u64,
        expected_sequence: u64,
    ) -> io::Result<Self> {
        let (header, raw_header, end) = read_header(file, limit, position, expected_sequence)?;
        if header.tx_flags & TX_START == 0 || header.shard_index != 0 {
            return Err(invalid_data("committed group does not start at shard zero"));
        }
        Ok(Self {
            file,
            limit,
            position,
            expected_sequence: expected_sequence
                .checked_add(1)
                .ok_or_else(|| invalid_data("journal sequence overflow during replay"))?,
            header,
            raw_header,
            payload: Vec::new(),
            payload_at: 0,
            payload_loaded: false,
            finished: false,
            end,
        })
    }

    pub(crate) fn kind(&self) -> u8 {
        self.header.record_kind
    }

    pub(crate) fn doc_rev(&self) -> u64 {
        self.header.doc_rev
    }

    /// Drains any unread payload and returns the exact next frame position.
    pub(crate) fn finish(mut self) -> io::Result<GroupReceipt> {
        let mut scratch = vec![0_u8; 64 * 1024].into_boxed_slice();
        while !self.finished {
            let count = self.read(&mut scratch)?;
            if count == 0 && !self.finished {
                return Err(invalid_data("committed group reader made no progress"));
            }
        }
        Ok(GroupReceipt {
            end: self.end,
            next_sequence: self.expected_sequence,
        })
    }

    /// Loads and verifies the current physical payload before exposing any byte.
    fn load_payload(&mut self) -> io::Result<()> {
        if self.payload_loaded {
            return Ok(());
        }
        let payload_len = usize::try_from(self.header.payload_len)
            .map_err(|_| invalid_data("journal payload exceeds address space"))?;
        let payload_offset = self
            .position
            .checked_add(RECORD_HEADER_BYTES as u64)
            .ok_or_else(|| invalid_data("journal payload offset overflow"))?;
        let mut payload = Vec::new();
        payload
            .try_reserve_exact(payload_len)
            .map_err(|_| io::Error::other("journal payload allocation failed"))?;
        payload.resize(payload_len, 0);
        read_exact_at(self.file, payload_offset, &mut payload)?;
        let trailer_offset = payload_offset
            .checked_add(self.header.payload_len)
            .ok_or_else(|| invalid_data("journal trailer offset overflow"))?;
        let mut trailer = [0_u8; 4];
        read_exact_at(self.file, trailer_offset, &mut trailer)?;
        if payload_crc(&self.raw_header, &payload) != u32::from_le_bytes(trailer) {
            return Err(invalid_data("journal payload CRC changed during replay"));
        }
        self.payload = payload;
        self.payload_at = 0;
        self.payload_loaded = true;
        Ok(())
    }

    /// Advances to the next shard after the current payload has been consumed.
    fn advance_frame(&mut self) -> io::Result<()> {
        if self.header.tx_flags & TX_END != 0 {
            self.finished = true;
            return Ok(());
        }
        self.position = self.end;
        let (header, raw_header, end) =
            read_header(self.file, self.limit, self.position, self.expected_sequence)?;
        let next_shard = self
            .header
            .shard_index
            .checked_add(1)
            .ok_or_else(|| invalid_data("journal shard index overflow during replay"))?;
        if header.tx_flags & TX_START != 0
            || header.record_kind != self.header.record_kind
            || header.tx_group_id != self.header.tx_group_id
            || header.doc_rev != self.header.doc_rev
            || header.shard_index != next_shard
        {
            return Err(invalid_data("committed group shards are inconsistent"));
        }
        self.expected_sequence = self
            .expected_sequence
            .checked_add(1)
            .ok_or_else(|| invalid_data("journal sequence overflow during replay"))?;
        self.header = header;
        self.raw_header = raw_header;
        self.end = end;
        self.payload.clear();
        self.payload_at = 0;
        self.payload_loaded = false;
        Ok(())
    }
}

impl Read for GroupReader<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        loop {
            if self.finished {
                return Ok(0);
            }
            self.load_payload()?;
            if self.payload_at < self.payload.len() {
                let amount = (self.payload.len() - self.payload_at).min(output.len());
                output[..amount]
                    .copy_from_slice(&self.payload[self.payload_at..self.payload_at + amount]);
                self.payload_at += amount;
                return Ok(amount);
            }
            self.advance_frame()?;
        }
    }
}

/// Reads and validates one frame header without allocating its payload.
fn read_header(
    file: &File,
    limit: u64,
    position: u64,
    expected_sequence: u64,
) -> io::Result<(RecordHeader, [u8; RECORD_HEADER_BYTES], u64)> {
    let mut raw = [0_u8; RECORD_HEADER_BYTES];
    read_exact_at(file, position, &mut raw)?;
    let header = decode_record_header(&raw, position).map_err(JournalStatus::into_io)?;
    if header.journal_seq != expected_sequence {
        return Err(invalid_data("journal sequence changed during replay"));
    }
    let end = frame_end(position, &header)
        .ok_or_else(|| invalid_data("journal frame offset overflow during replay"))?;
    if end > limit {
        return Err(invalid_data("committed prefix ends inside a frame"));
    }
    Ok((header, raw, end))
}
