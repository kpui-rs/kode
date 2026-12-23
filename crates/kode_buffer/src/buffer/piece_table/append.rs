// @author kongweiguang

//! Immutable in-memory source and the append-only edit buffer.

use std::sync::RwLock;

use crate::PieceSummary;
use crate::buffer::source::BackingSource;

#[derive(Debug)]
pub(super) struct AppendSource(RwLock<Vec<u8>>);

impl Default for AppendSource {
    fn default() -> Self {
        Self(RwLock::new(Vec::new()))
    }
}

impl AppendSource {
    pub(super) fn append(&self, bytes: &[u8]) -> std::io::Result<u64> {
        let mut buffer = self
            .0
            .write()
            .map_err(|_| std::io::Error::other("append buffer lock poisoned"))?;
        let start = buffer.len() as u64;
        buffer.extend_from_slice(bytes);
        Ok(start)
    }
}

impl BackingSource for AppendSource {
    fn len(&self) -> u64 {
        self.0.read().map_or(0, |buffer| buffer.len() as u64)
    }
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        let buffer = self
            .0
            .read()
            .map_err(|_| std::io::Error::other("append buffer lock poisoned"))?;
        let start = usize::try_from(offset)
            .map_err(|_| std::io::Error::other("offset exceeds address space"))?;
        if start >= buffer.len() {
            return Ok(0);
        }
        let count = destination.len().min(buffer.len() - start);
        destination[..count].copy_from_slice(&buffer[start..start + count]);
        Ok(count)
    }
    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        let buffer = self
            .0
            .read()
            .map_err(|_| std::io::Error::other("append buffer lock poisoned"))?;
        let from = usize::try_from(start)
            .map_err(|_| std::io::Error::other("offset exceeds address space"))?;
        let to = usize::try_from(end)
            .map_err(|_| std::io::Error::other("offset exceeds address space"))?;
        let text = std::str::from_utf8(
            buffer
                .get(from..to)
                .ok_or_else(|| std::io::Error::other("append range out of bounds"))?,
        )
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid append text"))?;
        Ok(PieceSummary::from_utf8(text))
    }
    fn is_boundary(&self, offset: u64) -> std::io::Result<bool> {
        let buffer = self
            .0
            .read()
            .map_err(|_| std::io::Error::other("append buffer lock poisoned"))?;
        let at = usize::try_from(offset)
            .map_err(|_| std::io::Error::other("offset exceeds address space"))?;
        Ok(at <= buffer.len()
            && (at == buffer.len() || at == 0 || buffer[at] & 0b1100_0000 != 0b1000_0000))
    }
}

#[derive(Debug)]
pub(super) struct MemorySource(Vec<u8>);

impl MemorySource {
    pub(super) fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl BackingSource for MemorySource {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        let start = usize::try_from(offset)
            .map_err(|_| std::io::Error::other("offset exceeds address space"))?;
        if start >= self.0.len() {
            return Ok(0);
        }
        let count = destination.len().min(self.0.len() - start);
        destination[..count].copy_from_slice(&self.0[start..start + count]);
        Ok(count)
    }
    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        let from = usize::try_from(start)
            .map_err(|_| std::io::Error::other("offset exceeds address space"))?;
        let to = usize::try_from(end)
            .map_err(|_| std::io::Error::other("offset exceeds address space"))?;
        let text = std::str::from_utf8(
            self.0
                .get(from..to)
                .ok_or_else(|| std::io::Error::other("memory range out of bounds"))?,
        )
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid memory text"))?;
        Ok(PieceSummary::from_utf8(text))
    }
    fn is_boundary(&self, offset: u64) -> std::io::Result<bool> {
        let at = usize::try_from(offset)
            .map_err(|_| std::io::Error::other("offset exceeds address space"))?;
        Ok(at <= self.0.len()
            && (at == self.0.len() || at == 0 || self.0[at] & 0b1100_0000 != 0b1000_0000))
    }
}
