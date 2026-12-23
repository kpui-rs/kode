// @author kongweiguang

//! Bounded random-access sources for CSV and TSV data.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

/// Read-only random-access byte source used by the streaming CSV index.
pub trait CsvSource: fmt::Debug + Send + Sync {
    /// Returns the source length captured for this index.
    fn len(&self) -> io::Result<u64>;

    /// Reports whether the captured source length is zero.
    fn is_empty(&self) -> io::Result<bool> {
        self.len().map(|length| length == 0)
    }

    /// Reads up to `buffer.len()` bytes beginning at a 64-bit file offset.
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize>;
}

/// In-memory source adapter retained for small files and tests.
#[derive(Clone, Debug)]
pub struct MemoryCsvSource {
    bytes: Arc<[u8]>,
}

impl MemoryCsvSource {
    /// Wraps an existing byte allocation without copying it.
    #[must_use]
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self {
            bytes: bytes.into(),
        }
    }

    /// Returns the shared byte slice held by this source.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl CsvSource for MemoryCsvSource {
    /// Returns the immutable slice length.
    fn len(&self) -> io::Result<u64> {
        u64::try_from(self.bytes.len()).map_err(|_| io::Error::other("CSV source is too large"))
    }

    /// Copies only the requested range and returns zero at or beyond EOF.
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let Ok(start) = usize::try_from(offset) else {
            return Ok(0);
        };
        let Some(tail) = self.bytes.get(start..) else {
            return Ok(0);
        };
        let count = tail.len().min(buffer.len());
        let source = tail
            .get(..count)
            .ok_or_else(|| io::Error::other("CSV source range changed"))?;
        let target = buffer
            .get_mut(..count)
            .ok_or_else(|| io::Error::other("CSV destination range is invalid"))?;
        target.copy_from_slice(source);
        Ok(count)
    }
}

/// Seek-backed adapter that serializes positional reads through one bounded reader handle.
pub struct CsvReaderSource<R> {
    reader: Mutex<R>,
    len: u64,
}

impl<R> fmt::Debug for CsvReaderSource<R> {
    /// Reports the captured length without exposing the wrapped reader.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CsvReaderSource")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl<R: Read + Seek + Send> CsvReaderSource<R> {
    /// Captures the reader length while restoring its original position.
    pub fn new(mut reader: R) -> io::Result<Self> {
        let original = reader.stream_position()?;
        let len = reader.seek(SeekFrom::End(0))?;
        reader.seek(SeekFrom::Start(original))?;
        Ok(Self {
            reader: Mutex::new(reader),
            len,
        })
    }
}

impl<R: Read + Seek + Send> CsvSource for CsvReaderSource<R> {
    /// Returns the length captured when the reader adapter was created.
    fn len(&self) -> io::Result<u64> {
        Ok(self.len)
    }

    /// Seeks and reads one bounded range under the adapter's reader mutex.
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if offset >= self.len || buffer.is_empty() {
            return Ok(0);
        }
        let mut reader = self
            .reader
            .lock()
            .map_err(|_| io::Error::other("CSV reader lock is poisoned"))?;
        reader.seek(SeekFrom::Start(offset))?;
        let remaining = self.len.saturating_sub(offset);
        let bounded = usize::try_from(remaining.min(buffer.len() as u64))
            .map_err(|_| io::Error::other("CSV read length is not representable"))?;
        reader.read(&mut buffer[..bounded])
    }
}

/// File-backed CSV adapter for disk streaming.
pub type CsvFileSource = CsvReaderSource<File>;
