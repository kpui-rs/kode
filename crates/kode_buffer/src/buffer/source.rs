// @author kongweiguang

//! Copy-based source readers used by the piece tree and paged buffer.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Mutex;

use crate::PieceSummary;

/// Read-only byte source whose ranges are addressed with 64-bit offsets.
pub trait BackingSource: Send + Sync + std::fmt::Debug {
    /// Returns the source byte length.
    fn len(&self) -> u64;

    /// Returns whether the source contains no bytes.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Copies up to the destination length from the requested source offset.
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize>;

    /// Summarizes a valid UTF-8 range. Implementations may answer synthetic ranges analytically.
    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary>;

    /// Reports whether the byte offset is a UTF-8 scalar boundary.
    fn is_boundary(&self, offset: u64) -> std::io::Result<bool>;
}

/// File-backed source with copied reads and a serialized seek/read pair.
#[derive(Debug)]
pub(crate) struct FileSource {
    file: Mutex<File>,
    len: u64,
}

impl FileSource {
    /// Opens a file as a read-only source and captures its current length.
    pub(crate) fn open(path: &std::path::Path) -> std::io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            file: Mutex::new(file),
            len,
        })
    }
}

impl BackingSource for FileSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        if offset >= self.len || destination.is_empty() {
            return Ok(0);
        }
        let count = usize::try_from((self.len - offset).min(destination.len() as u64))
            .unwrap_or(destination.len());
        let mut file = self
            .file
            .lock()
            .map_err(|_| std::io::Error::other("file source lock poisoned"))?;
        file.seek(SeekFrom::Start(offset))?;
        file.read(&mut destination[..count])
    }

    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        if start > end || end > self.len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source summary range out of bounds",
            ));
        }
        let mut cursor = start;
        let mut result = PieceSummary::empty();
        let mut bytes = vec![0_u8; 4096 + 4];
        while cursor < end {
            let wanted = usize::try_from((end - cursor).min(4096)).unwrap_or(4096);
            let count = self.read_at(cursor, &mut bytes[..wanted])?;
            if count == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "source changed during summary",
                ));
            }
            let mut valid = count;
            while valid > 0 && std::str::from_utf8(&bytes[..valid]).is_err() {
                valid -= 1;
            }
            if valid == 0 {
                let mut extended = count;
                while extended < bytes.len() && cursor + (extended as u64) < end {
                    let extra =
                        self.read_at(cursor + extended as u64, &mut bytes[extended..extended + 1])?;
                    if extra == 0 {
                        break;
                    }
                    extended += extra;
                    if std::str::from_utf8(&bytes[..extended]).is_ok() {
                        valid = extended;
                        break;
                    }
                }
            }
            if valid == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "source contains invalid UTF-8",
                ));
            }
            let text = std::str::from_utf8(&bytes[..valid]).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "source contains invalid UTF-8",
                )
            })?;
            result = result.combine(PieceSummary::from_utf8(text));
            cursor += valid as u64;
        }
        if cursor != end {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "summary endpoint splits a UTF-8 scalar",
            ));
        }
        Ok(result)
    }

    fn is_boundary(&self, offset: u64) -> std::io::Result<bool> {
        if offset > self.len {
            return Ok(false);
        }
        if offset == self.len || offset == 0 {
            return Ok(true);
        }
        let mut byte = [0_u8; 1];
        if self.read_at(offset, &mut byte)? == 0 {
            return Ok(false);
        }
        Ok(byte[0] & 0b1100_0000 != 0b1000_0000)
    }
}

/// A bounded view over another source, used to hide an encoding BOM from document coordinates.
#[derive(Debug)]
pub(crate) struct SliceSource {
    source: std::sync::Arc<dyn BackingSource>,
    start: u64,
    len: u64,
}

impl SliceSource {
    /// Creates a source view over `start..start + len` after validating its bounds.
    pub(crate) fn new(
        source: std::sync::Arc<dyn BackingSource>,
        start: u64,
        len: u64,
    ) -> std::io::Result<Self> {
        if start.checked_add(len).is_none_or(|end| end > source.len()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source slice is out of bounds",
            ));
        }
        Ok(Self { source, start, len })
    }
}

impl BackingSource for SliceSource {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        if offset > self.len {
            return Ok(0);
        }
        self.source.read_at(self.start + offset, destination)
    }
    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        if start > end || end > self.len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source slice summary range is out of bounds",
            ));
        }
        self.source.summarize(self.start + start, self.start + end)
    }
    fn is_boundary(&self, offset: u64) -> std::io::Result<bool> {
        Ok(offset <= self.len && self.source.is_boundary(self.start + offset)?)
    }
}

#[derive(Clone, Debug)]
pub struct SparseAsciiSource {
    len: u64,
    line_feeds: Vec<u64>,
}

impl SparseAsciiSource {
    /// Creates an ASCII `a` span with LF bytes at sorted absolute offsets.
    pub fn new(len: u64, line_feeds: Vec<u64>) -> std::io::Result<Self> {
        if line_feeds.iter().any(|offset| *offset >= len)
            || line_feeds.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "line feed offsets must be sorted and in range",
            ));
        }
        Ok(Self { len, line_feeds })
    }
}

impl BackingSource for SparseAsciiSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        if offset >= self.len || destination.is_empty() {
            return Ok(0);
        }
        let count = usize::try_from((self.len - offset).min(destination.len() as u64))
            .unwrap_or(destination.len());
        destination[..count].fill(b'a');
        let end = offset + count as u64;
        let first = self.line_feeds.partition_point(|lf| *lf < offset);
        for lf in self.line_feeds[first..].iter().take_while(|lf| **lf < end) {
            destination[(*lf - offset) as usize] = b'\n';
        }
        Ok(count)
    }

    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        if start > end || end > self.len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source summary range out of bounds",
            ));
        }
        if start == end {
            return Ok(PieceSummary::empty());
        }
        let first_index = self.line_feeds.partition_point(|lf| *lf < start);
        let end_index = self.line_feeds.partition_point(|lf| *lf < end);
        let breaks = &self.line_feeds[first_index..end_index];
        let first_line = breaks.first().map_or(end - start, |lf| lf - start);
        let last_line = breaks.last().map_or(end - start, |lf| end - lf - 1);
        let mut max_line = first_line.max(last_line);
        for pair in breaks.windows(2) {
            max_line = max_line.max(pair[1] - pair[0] - 1);
        }
        Ok(PieceSummary::from_ascii_metrics(
            end - start,
            breaks.len() as u64,
            first_line,
            last_line,
            max_line,
            crate::summary::SummaryEdges {
                starts_with_lf: self.line_feeds.binary_search(&start).is_ok(),
                ends_with_cr: false,
            },
        ))
    }

    fn is_boundary(&self, offset: u64) -> std::io::Result<bool> {
        Ok(offset <= self.len)
    }
}
