// @author kongweiguang
#![deny(unsafe_code)]

//! Transactional piece replacement with bounded immutable input chunks.

use std::io::Read;
use std::sync::Arc;

use super::PieceTable;
use super::append::MemorySource;
use super::tree::{Link, Node, Piece, merge, split};
use crate::{BufferError, ByteOffset};

const INPUT_CHUNK_BYTES: usize = 64 * 1024;

impl PieceTable {
    /// Replaces a range without sharing mutable append storage with any snapshot.
    pub fn replace(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        inserted: &str,
    ) -> Result<String, BufferError> {
        let removed = String::from_utf8(self.read_range(start, end)?)
            .map_err(|_| BufferError::InvalidText)?;
        if inserted.len() <= INPUT_CHUNK_BYTES {
            self.replace_small_str(start, end, inserted)?;
        } else {
            self.replace_from_reader(start, end, &mut inserted.as_bytes())?;
        }
        Ok(removed)
    }

    /// Fast path for in-memory edits up to 64 KiB that avoids allocating 128 KiB streaming buffers.
    fn replace_small_str(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        inserted: &str,
    ) -> Result<(), BufferError> {
        if start.0 > end.0 || end.0 > self.len() {
            return Err(BufferError::SelectionOutOfBounds {
                offset: end,
                doc_len: ByteOffset(self.len()),
            });
        }
        if !self.is_boundary(start)? {
            return Err(BufferError::InvalidUtf8Boundary { offset: start });
        }
        if !self.is_boundary(end)? {
            return Err(BufferError::InvalidUtf8Boundary { offset: end });
        }
        let (left, rest) = split(self.root.clone(), start.0).map_err(io_failure)?;
        let (_, right) = split(rest, end.0 - start.0).map_err(io_failure)?;
        let middle = if inserted.is_empty() {
            None
        } else {
            let bytes = inserted.as_bytes().to_vec();
            let len = bytes.len() as u64;
            let piece = Piece {
                source: Arc::new(MemorySource::new(bytes)),
                start: 0,
                len,
                index: None,
            };
            Some(Arc::new(Node::new(piece).map_err(io_failure)?))
        };
        let candidate =
            merge(merge(left, middle).map_err(io_failure)?, right).map_err(io_failure)?;
        self.root = candidate;
        Ok(())
    }

    /// Builds the candidate root from bounded chunks and publishes it only on success.
    ///
    /// This is the production replay and edit primitive. A failed read or UTF-8
    /// validation drops every new piece because no mutable arena is shared with
    /// the current root or any older snapshot.
    pub(crate) fn replace_from_reader(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        reader: &mut dyn Read,
    ) -> Result<(), BufferError> {
        if start.0 > end.0 || end.0 > self.len() {
            return Err(BufferError::SelectionOutOfBounds {
                offset: end,
                doc_len: ByteOffset(self.len()),
            });
        }
        if !self.is_boundary(start)? {
            return Err(BufferError::InvalidUtf8Boundary { offset: start });
        }
        if !self.is_boundary(end)? {
            return Err(BufferError::InvalidUtf8Boundary { offset: end });
        }
        let (left, rest) = split(self.root.clone(), start.0).map_err(io_failure)?;
        let (_, right) = split(rest, end.0 - start.0).map_err(io_failure)?;
        let middle = read_middle(reader)?;
        let candidate =
            merge(merge(left, middle).map_err(io_failure)?, right).map_err(io_failure)?;
        self.root = candidate;
        Ok(())
    }
}

/// Reads one logical string into independent bounded pieces, retaining at most
/// three trailing bytes when a UTF-8 scalar crosses an input buffer boundary.
fn read_middle(reader: &mut dyn Read) -> Result<Link, BufferError> {
    let mut middle = None;
    let mut pending = Vec::with_capacity(INPUT_CHUNK_BYTES + 4);
    let mut input = vec![0_u8; INPUT_CHUNK_BYTES].into_boxed_slice();
    loop {
        let count = match reader.read(&mut input) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(BufferError::IoFailure),
        };
        pending.extend_from_slice(&input[..count]);
        let valid = valid_prefix(&pending)?;
        if valid == 0 {
            continue;
        }
        let bytes: Vec<u8> = pending.drain(..valid).collect();
        let piece = Piece {
            source: Arc::new(MemorySource::new(bytes)),
            start: 0,
            len: valid as u64,
            index: None,
        };
        let node = Some(Arc::new(Node::new(piece).map_err(io_failure)?));
        middle = merge(middle, node).map_err(io_failure)?;
    }
    if pending.is_empty() {
        Ok(middle)
    } else {
        Err(BufferError::InvalidText)
    }
}

/// Returns the valid prefix length and accepts only an incomplete trailing scalar.
fn valid_prefix(bytes: &[u8]) -> Result<usize, BufferError> {
    match std::str::from_utf8(bytes) {
        Ok(_) => Ok(bytes.len()),
        Err(error) if error.error_len().is_none() => Ok(error.valid_up_to()),
        Err(_) => Err(BufferError::InvalidText),
    }
}

fn io_failure(_error: std::io::Error) -> BufferError {
    BufferError::IoFailure
}
