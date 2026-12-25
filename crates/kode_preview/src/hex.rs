// @author kongweiguang

//! Fixed 64 KiB hexadecimal paging with 64-bit offsets and sparse test sources.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

mod cache;

#[cfg(test)]
mod tests;

pub use cache::{
    HexByteInspection, MAX_HEX_RESIDENT_PAGES, PagedHexCache, inspect_bytes, parse_hex_offset,
};

/// Fixed byte count read for each hexadecimal preview page.
pub const HEX_PAGE_BYTES: usize = 65_536;
const HEX_ROW_BYTES: usize = 16;

/// Random-access byte source used by the paged hex viewer.
pub trait HexSource: fmt::Debug + Send + Sync {
    /// Returns the captured source length as a 64-bit value.
    fn len(&self) -> io::Result<u64>;

    /// Reports whether the captured source is empty.
    fn is_empty(&self) -> io::Result<bool> {
        self.len().map(|length| length == 0)
    }

    /// Reads up to the destination length beginning at a 64-bit byte offset.
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize>;
}

/// Seek-backed file source that serializes bounded positional reads.
pub struct FileHexSource {
    file: Mutex<File>,
    len: u64,
}

impl fmt::Debug for FileHexSource {
    /// Reports the captured file length without exposing the file handle.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileHexSource")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl FileHexSource {
    /// Captures the length of an open file and restores its original cursor.
    pub fn new(mut file: File) -> io::Result<Self> {
        let original = file.stream_position()?;
        let len = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(original))?;
        Ok(Self {
            file: Mutex::new(file),
            len,
        })
    }

    /// Opens a file and creates a bounded seek-backed source.
    pub fn open(path: impl AsRef<std::path::Path>) -> io::Result<Self> {
        Self::new(File::open(path)?)
    }
}

impl HexSource for FileHexSource {
    /// Returns the length captured when the file source was created.
    fn len(&self) -> io::Result<u64> {
        Ok(self.len)
    }

    /// Seeks and reads at most the bytes remaining in the captured file.
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
        if offset >= self.len || destination.is_empty() {
            return Ok(0);
        }
        let mut file = self
            .file
            .lock()
            .map_err(|_| io::Error::other("hex file lock is poisoned"))?;
        file.seek(SeekFrom::Start(offset))?;
        let remaining = self.len.saturating_sub(offset);
        let size = usize::try_from(remaining.min(destination.len() as u64))
            .map_err(|_| io::Error::other("hex read length is not representable"))?;
        file.read(&mut destination[..size])
    }
}

/// Sparse synthetic source whose default byte and patched ranges need little memory.
#[derive(Clone, Debug)]
pub struct SparseHexSource {
    len: u64,
    fill: u8,
    patches: BTreeMap<u64, Vec<u8>>,
}

impl SparseHexSource {
    /// Creates a large logical file without allocating its unwritten bytes.
    #[must_use]
    pub fn new(len: u64, fill: u8) -> Self {
        Self {
            len,
            fill,
            patches: BTreeMap::new(),
        }
    }

    /// Writes a small test range into the sparse source, clipped at the logical EOF.
    pub fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        if offset >= self.len || bytes.is_empty() {
            return Ok(());
        }
        let available = self.len.saturating_sub(offset);
        let count = usize::try_from(available.min(bytes.len() as u64))
            .map_err(|_| io::Error::other("sparse write length is not representable"))?;
        let mut patch = Vec::new();
        patch
            .try_reserve_exact(count)
            .map_err(|_| io::Error::other("sparse patch allocation failed"))?;
        patch.extend_from_slice(
            bytes
                .get(..count)
                .ok_or_else(|| io::Error::other("sparse patch range is invalid"))?,
        );
        self.patches.insert(offset, patch);
        Ok(())
    }
}

impl HexSource for SparseHexSource {
    /// Returns the synthetic logical file length.
    fn len(&self) -> io::Result<u64> {
        Ok(self.len)
    }

    /// Fills the requested range and overlays any intersecting sparse patches.
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
        if offset >= self.len || destination.is_empty() {
            return Ok(0);
        }
        let count = usize::try_from(
            self.len
                .saturating_sub(offset)
                .min(destination.len() as u64),
        )
        .map_err(|_| io::Error::other("sparse read length is not representable"))?;
        let end = offset
            .checked_add(u64::try_from(count).map_err(|_| io::Error::other("read overflow"))?)
            .ok_or_else(|| io::Error::other("read range overflow"))?;
        destination
            .get_mut(..count)
            .ok_or_else(|| io::Error::other("sparse destination range is invalid"))?
            .fill(self.fill);
        for (patch_start, patch) in self.patches.range(..end) {
            let patch_end = patch_start
                .checked_add(
                    u64::try_from(patch.len()).map_err(|_| io::Error::other("patch overflow"))?,
                )
                .ok_or_else(|| io::Error::other("patch range overflow"))?;
            let overlap_start = offset.max(*patch_start);
            let overlap_end = end.min(patch_end);
            if overlap_start >= overlap_end {
                continue;
            }
            let source_start = usize::try_from(overlap_start.saturating_sub(*patch_start))
                .map_err(|_| io::Error::other("patch offset is not representable"))?;
            let target_start = usize::try_from(overlap_start.saturating_sub(offset))
                .map_err(|_| io::Error::other("target offset is not representable"))?;
            let overlap_len = usize::try_from(overlap_end.saturating_sub(overlap_start))
                .map_err(|_| io::Error::other("patch span is not representable"))?;
            let source_end = source_start
                .checked_add(overlap_len)
                .ok_or_else(|| io::Error::other("patch source range overflow"))?;
            let target_end = target_start
                .checked_add(overlap_len)
                .ok_or_else(|| io::Error::other("patch target range overflow"))?;
            let source = patch
                .get(source_start..source_end)
                .ok_or_else(|| io::Error::other("sparse patch range is invalid"))?;
            let target = destination
                .get_mut(target_start..target_end)
                .ok_or_else(|| io::Error::other("sparse target range is invalid"))?;
            target.copy_from_slice(source);
        }
        Ok(count)
    }
}

/// Failure while constructing or reading a hexadecimal page.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HexError {
    /// Source length or offset arithmetic could not be represented.
    InvalidRange,
    /// The source failed during a bounded read or changed before the page completed.
    SourceReadFailed,
    /// The fixed page buffer could not be reserved.
    AllocationFailed,
}

impl fmt::Display for HexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRange => f.write_str("hex page offset is invalid"),
            Self::SourceReadFailed => f.write_str("hex source read failed or ended early"),
            Self::AllocationFailed => f.write_str("hex page allocation failed"),
        }
    }
}

impl std::error::Error for HexError {}

/// One immutable page of bytes starting at its exact 64-bit source offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HexPage {
    offset: u64,
    bytes: Vec<u8>,
}

impl HexPage {
    /// Returns the exact 64-bit file offset of the first byte.
    #[must_use]
    pub const fn offset(&self) -> u64 {
        self.offset
    }

    /// Returns bytes in source order, up to 64 KiB.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Paged view over any seekable or synthetic `HexSource` implementation.
#[derive(Clone, Debug)]
pub struct HexViewer {
    source: Arc<dyn HexSource>,
    source_len: u64,
}

impl HexViewer {
    /// Captures an immutable source length for page navigation.
    pub fn new(source: Arc<dyn HexSource>) -> Result<Self, HexError> {
        let source_len = source.len().map_err(|_| HexError::SourceReadFailed)?;
        Ok(Self { source, source_len })
    }

    /// Returns the captured logical file length.
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.source_len
    }

    /// Reports whether the captured source has no bytes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.source_len == 0
    }

    /// Reads the page at a zero-based 64 KiB page number.
    pub fn read_page(&self, page_index: u64) -> Result<Option<HexPage>, HexError> {
        let offset = page_index
            .checked_mul(HEX_PAGE_BYTES as u64)
            .ok_or(HexError::InvalidRange)?;
        self.read_page_at(offset)
    }

    /// Reads up to one fixed 64 KiB page beginning at any exact 64-bit offset.
    pub fn read_page_at(&self, offset: u64) -> Result<Option<HexPage>, HexError> {
        if offset >= self.source_len {
            return Ok(None);
        }
        let remaining = self.source_len.saturating_sub(offset);
        let page_len = usize::try_from(remaining.min(HEX_PAGE_BYTES as u64))
            .map_err(|_| HexError::InvalidRange)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(page_len)
            .map_err(|_| HexError::AllocationFailed)?;
        bytes.resize(page_len, 0);
        let mut filled = 0_usize;
        while filled < page_len {
            let read_offset = offset
                .checked_add(u64::try_from(filled).map_err(|_| HexError::InvalidRange)?)
                .ok_or(HexError::InvalidRange)?;
            let available = page_len.saturating_sub(filled);
            let read = self
                .source
                .read_at(read_offset, &mut bytes[filled..])
                .map_err(|_| HexError::SourceReadFailed)?;
            if read > available {
                return Err(HexError::SourceReadFailed);
            }
            if read == 0 {
                return Err(HexError::SourceReadFailed);
            }
            filled = filled.checked_add(read).ok_or(HexError::InvalidRange)?;
        }
        Ok(Some(HexPage { offset, bytes }))
    }
}

/// Formats 16-byte rows with exact offsets, grouped hex bytes, and printable ASCII.
#[must_use]
pub fn format_hex_page(page: &HexPage) -> String {
    use core::fmt::Write as _;

    let mut output = String::new();
    for (row_index, row) in page.bytes.chunks(HEX_ROW_BYTES).enumerate() {
        let row_offset = page
            .offset
            .saturating_add((row_index.saturating_mul(HEX_ROW_BYTES)) as u64);
        let _ = write!(output, "{row_offset:016X}  ");
        for column in 0..HEX_ROW_BYTES {
            if let Some(byte) = row.get(column) {
                let _ = write!(output, "{byte:02X} ");
            } else {
                output.push_str("   ");
            }
            if column == 7 {
                output.push(' ');
            }
        }
        output.push_str(" | ");
        for byte in row {
            output.push(if (0x20..=0x7e).contains(byte) {
                char::from(*byte)
            } else {
                '.'
            });
        }
        output.push('\n');
    }
    output
}
