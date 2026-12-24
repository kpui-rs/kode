// @author kongweiguang
#![deny(unsafe_code)]

//! Copy-based source readers used by the piece tree and paged buffer.

use std::fs::File;
#[cfg(not(unix))]
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::index::{MAX_POSITIONAL_READ_BYTES, ProgressiveSparseIndex};
use super::mmap_paged::FileFingerprint;
use crate::PieceSummary;

/// Source consistency mode selected while capturing or opening a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceConsistencyPolicy {
    /// Immutable, owned bytes captured from a small file.
    OwnedMemory,
    /// A stable file identity opened without write sharing.
    StableHandle,
    /// A source that may change externally and must remain read-only.
    LiveReadOnly,
}

/// Priority class for a bounded positional source read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadClass {
    /// Background sparse-index work uses only its two reserved slots.
    Background,
    /// Interactive work uses its two reserved slots.
    Interactive,
}

/// Cancellation signal observed while a positional read is pending.
#[derive(Clone, Debug, Default)]
pub struct ReadCancellation(Arc<AtomicBool>);

impl ReadCancellation {
    /// Requests cancellation of reads using this signal.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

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

    /// Copies a positional range using the requested reservation class.
    fn read_at_with_class(
        &self,
        offset: u64,
        destination: &mut [u8],
        _class: ReadClass,
    ) -> std::io::Result<usize> {
        self.read_at(offset, destination)
    }

    /// Copies a positional range while observing a caller-owned cancellation signal.
    fn read_at_cancellable(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
        cancellation: &ReadCancellation,
    ) -> std::io::Result<usize> {
        if cancellation.is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "positional read cancelled",
            ));
        }
        self.read_at_with_class(offset, destination, class)
    }

    /// Returns the source consistency policy represented by this source.
    fn consistency_policy(&self) -> SourceConsistencyPolicy {
        SourceConsistencyPolicy::OwnedMemory
    }

    /// Returns the progressive index attached to this source, when present.
    fn progressive_index(&self) -> Option<Arc<ProgressiveSparseIndex>> {
        None
    }
}

/// File-backed source with copied reads and a serialized seek/read pair.
#[derive(Debug)]
pub(crate) struct FileSource {
    file: Mutex<File>,
    len: u64,
    index: Option<Arc<ProgressiveSparseIndex>>,
    policy: SourceConsistencyPolicy,
    fingerprint: FileFingerprint,
}

impl FileSource {
    /// Opens a file as a live read-only source and captures its current length.
    ///
    /// The standard handle permits external writers, so mutable-inode reads must not claim
    /// stable identity. Callers with a private immutable copy can request `StableHandle`.
    pub(crate) fn open(path: &std::path::Path) -> std::io::Result<Self> {
        Self::open_with_policy(path, SourceConsistencyPolicy::LiveReadOnly)
    }

    /// Opens a portable read-only source with the requested policy identity.
    pub(crate) fn open_with_policy(
        path: &std::path::Path,
        policy: SourceConsistencyPolicy,
    ) -> std::io::Result<Self> {
        Self::from_file(File::open(path)?, policy)
    }

    /// Transfers an existing verified handle without reopening its path.
    pub(crate) fn from_file(file: File, policy: SourceConsistencyPolicy) -> std::io::Result<Self> {
        let fingerprint = super::mmap_win32::fingerprint_open_file(&file)?;
        let len = file.metadata()?.len();
        let index = if len >= crate::MMAP_STRATEGY_THRESHOLD_BYTES
            || policy == SourceConsistencyPolicy::LiveReadOnly
        {
            Some(Arc::new(ProgressiveSparseIndex::new(len)?))
        } else {
            None
        };
        Ok(Self {
            file: Mutex::new(file),
            len,
            index,
            policy,
            fingerprint,
        })
    }

    /// Returns the identity and digest captured from this source's own handle.
    pub(crate) const fn fingerprint(&self) -> FileFingerprint {
        self.fingerprint
    }
}

impl BackingSource for FileSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        let count = bounded_read_len(self.len, offset, destination.len());
        if count == 0 {
            return Ok(0);
        }
        let file = self
            .file
            .lock()
            .map_err(|_| std::io::Error::other("file source lock poisoned"))?;
        #[cfg(unix)]
        {
            file.read_at(&mut destination[..count], offset)
        }
        #[cfg(not(unix))]
        {
            let mut file = file;
            file.seek(SeekFrom::Start(offset))?;
            file.read(&mut destination[..count])
        }
    }

    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        if start > end || end > self.len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source summary range out of bounds",
            ));
        }
        if let Some(summary) = self
            .index
            .as_ref()
            .and_then(|index| index.summary_if_ready(start, end))
        {
            return Ok(summary);
        }
        if end - start > MAX_POSITIONAL_READ_BYTES as u64 && self.index.is_some() {
            return Ok(PieceSummary::pending(end - start));
        }
        summarize_source(self, start, end)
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

    fn consistency_policy(&self) -> SourceConsistencyPolicy {
        self.policy
    }

    fn progressive_index(&self) -> Option<Arc<ProgressiveSparseIndex>> {
        self.index.as_ref().map(Arc::clone)
    }
}

/// Clamps a positional read to the captured source length without overflowing offsets.
fn bounded_read_len(source_len: u64, offset: u64, destination_len: usize) -> usize {
    if offset >= source_len || destination_len == 0 {
        return 0;
    }
    destination_len.min(usize::try_from(source_len - offset).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::bounded_read_len;

    /// Checks range clamping and offsets beyond the captured source length.
    #[test]
    fn bounded_read_window_clamps_offsets_and_lengths() {
        assert_eq!(bounded_read_len(10, 7, 8), 3);
        assert_eq!(bounded_read_len(10, 10, 8), 0);
        assert_eq!(bounded_read_len(10, u64::MAX, 8), 0);
        assert_eq!(bounded_read_len(10, 0, 0), 0);
    }
}

/// Summarizes a bounded range without traversing the rest of its source.
pub(super) fn summarize_source(
    source: &dyn BackingSource,
    start: u64,
    end: u64,
) -> std::io::Result<PieceSummary> {
    let mut cursor = start;
    let mut summary = PieceSummary::empty();
    let mut bytes = vec![0_u8; MAX_POSITIONAL_READ_BYTES + 4];
    while cursor < end {
        let wanted = (end - cursor).min(MAX_POSITIONAL_READ_BYTES as u64) as usize;
        let count = source.read_at(cursor, &mut bytes[..wanted])?;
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
        summary = summary.combine(PieceSummary::from_utf8(text));
        cursor += valid as u64;
    }
    if cursor != end {
        return Ok(PieceSummary::pending(end - start));
    }
    Ok(summary)
}

/// A bounded view over another source, used to hide an encoding BOM from document coordinates.
#[derive(Debug)]
pub(crate) struct SliceSource {
    source: Arc<dyn BackingSource>,
    start: u64,
    len: u64,
    index: Option<Arc<ProgressiveSparseIndex>>,
}

impl SliceSource {
    /// Creates a source view over `start..start + len` after validating its bounds.
    pub(crate) fn new(
        source: Arc<dyn BackingSource>,
        start: u64,
        len: u64,
    ) -> std::io::Result<Self> {
        if start.checked_add(len).is_none_or(|end| end > source.len()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source slice is out of bounds",
            ));
        }
        let index = if source.progressive_index().is_some() {
            Some(Arc::new(ProgressiveSparseIndex::new(len)?))
        } else {
            None
        };
        Ok(Self {
            source,
            start,
            len,
            index,
        })
    }
}

impl BackingSource for SliceSource {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> std::io::Result<usize> {
        if offset >= self.len || destination.is_empty() {
            return Ok(0);
        }
        let amount = destination
            .len()
            .min(usize::try_from(self.len - offset).unwrap_or(usize::MAX));
        self.source
            .read_at(self.start + offset, &mut destination[..amount])
    }
    fn summarize(&self, start: u64, end: u64) -> std::io::Result<PieceSummary> {
        if start > end || end > self.len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source slice summary range is out of bounds",
            ));
        }
        if let Some(summary) = self
            .index
            .as_ref()
            .and_then(|index| index.summary_if_ready(start, end))
        {
            return Ok(summary);
        }
        if self.index.is_some() && end - start > MAX_POSITIONAL_READ_BYTES as u64 {
            return Ok(PieceSummary::pending(end - start));
        }
        self.source.summarize(self.start + start, self.start + end)
    }
    fn is_boundary(&self, offset: u64) -> std::io::Result<bool> {
        Ok(offset <= self.len && self.source.is_boundary(self.start + offset)?)
    }
    fn read_at_with_class(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
    ) -> std::io::Result<usize> {
        if offset > self.len {
            return Ok(0);
        }
        let amount = destination
            .len()
            .min(usize::try_from(self.len - offset).unwrap_or(usize::MAX));
        self.source
            .read_at_with_class(self.start + offset, &mut destination[..amount], class)
    }
    fn read_at_cancellable(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
        cancellation: &ReadCancellation,
    ) -> std::io::Result<usize> {
        if offset >= self.len {
            return Ok(0);
        }
        let amount = destination
            .len()
            .min(usize::try_from(self.len - offset).unwrap_or(usize::MAX));
        self.source.read_at_cancellable(
            self.start + offset,
            &mut destination[..amount],
            class,
            cancellation,
        )
    }
    fn consistency_policy(&self) -> SourceConsistencyPolicy {
        self.source.consistency_policy()
    }
    fn progressive_index(&self) -> Option<Arc<ProgressiveSparseIndex>> {
        self.index.as_ref().map(Arc::clone)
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
