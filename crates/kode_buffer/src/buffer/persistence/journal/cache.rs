// @author kongweiguang
#![deny(unsafe_code)]

//! Validated append caching and exact committed-payload retry checks.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;
use crate::{ByteOffset, DocumentRevision, Edit};

#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

use super::scan::{ScanOutcome, ScanReport};

#[cfg(test)]
static FAIL_NEXT_CACHE_BUILD: AtomicBool = AtomicBool::new(false);

/// Arms one optional cache-construction failure for durable append regression tests.
#[cfg(test)]
pub(crate) fn fail_next_cache_build() {
    FAIL_NEXT_CACHE_BUILD.store(true, Ordering::Release);
}

fn take_cache_failure() -> bool {
    #[cfg(test)]
    {
        FAIL_NEXT_CACHE_BUILD.swap(false, Ordering::AcqRel)
    }
    #[cfg(not(test))]
    {
        false
    }
}
use super::commit::maybe_compact;
use super::{AppendContext, PreparedAppend, delta, frame, invalid_data, replay, scan_file};

/// Validated append state reused only while the exclusive stream identity is unchanged.
#[derive(Debug)]
pub(crate) struct AppendCache {
    file: File,
    #[cfg(windows)]
    identity: FileFingerprint,
    #[cfg(windows)]
    file_len: u64,
    pub(crate) report: ScanReport,
}

impl AppendCache {
    /// Scans one generation on reopen, uncertainty, or detected external change.
    pub(crate) fn open(path: &Path, source: Option<FileFingerprint>) -> io::Result<Option<Self>> {
        if take_cache_failure() {
            return Err(io::Error::other("injected cache reopen failure"));
        }
        let file = match crate::buffer::mmap_win32::open_wal_exclusive(path, true) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let report = scan_file(&file, source)?;
        Self::from_file(&file, report).map(Some)
    }

    pub(super) fn from_file(file: &File, report: ScanReport) -> io::Result<Self> {
        if take_cache_failure() {
            return Err(io::Error::other("injected cache construction failure"));
        }
        Ok(Self {
            file: file.try_clone()?,
            #[cfg(windows)]
            identity: crate::buffer::mmap_win32::fingerprint_of_file(file)?,
            #[cfg(windows)]
            file_len: file.metadata()?.len(),
            report,
        })
    }

    /// Clones the exclusive handle for one append without reopening the path.
    pub(super) fn try_clone(&self) -> io::Result<File> {
        self.file.try_clone()
    }

    /// Windows reuses CRC state only while the exclusive handle excludes writers.
    #[cfg(windows)]
    pub(super) fn revalidate(&self, path: &Path) -> bool {
        let Ok(file) = File::open(path) else {
            return false;
        };
        let Ok(identity) = crate::buffer::mmap_win32::fingerprint_of_file(&file) else {
            return false;
        };
        let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
            return false;
        };
        length == self.file_len
            && identity.volume_serial == self.identity.volume_serial
            && identity.file_index == self.identity.file_index
            && identity.file_size == self.identity.file_size
            && identity.last_write_time == self.identity.last_write_time
    }

    /// Portable builds cannot prove writer exclusion and always rescan the chain.
    #[cfg(not(windows))]
    pub(super) fn revalidate(&self, _path: &Path) -> bool {
        false
    }
}

/// Updates validated append metadata without rescanning frames just written.
pub(super) fn cache_after_append(
    file: &File,
    context: &AppendContext<'_>,
    prepared: &PreparedAppend,
    receipt: frame::ShardReceipt,
    length: u64,
) -> io::Result<AppendCache> {
    let mut report = prepared.report.clone();
    report.outcome = ScanOutcome::Clean;
    report.physical_valid_end = length;
    report.committed_group_end = length;
    report.committed_sequence = receipt.last_sequence;
    report.committed_doc_rev = context.revision.raw();
    report.doc_group_count = report
        .doc_group_count
        .checked_add(1)
        .ok_or_else(|| invalid_data("journal group count overflow"))?;
    report.max_tx_group_id = report.max_tx_group_id.max(prepared.next_group);
    AppendCache::from_file(file, report)
}

/// Invalidates cached state after compaction or an uncertain compaction result.
pub(super) fn finish_compaction(
    context: &AppendContext<'_>,
    length: u64,
    cache: &mut Option<AppendCache>,
) -> io::Result<()> {
    if length > context.hooks.compaction_threshold_bytes {
        // Replacement requires the exclusive WAL handle to be closed first.
        *cache = None;
    }
    match maybe_compact(context, length) {
        Ok(true) => {
            *cache = None;
            Ok(())
        }
        Ok(false) => Ok(()),
        Err(error) => {
            *cache = None;
            Err(error)
        }
    }
}

/// Compares a committed payload with the exact canonical bytes of a retry task.
pub(super) fn committed_payload_matches(
    file: &File,
    report: &ScanReport,
    revision: DocumentRevision,
    edits: &[Edit],
    current: &PieceTable,
) -> io::Result<bool> {
    if report.committed_doc_rev != revision.raw() {
        return Ok(false);
    }
    let mut position = frame::HEADER_BYTES as u64;
    let mut expected_sequence = 1_u64;
    while position < report.committed_group_end {
        let mut group = replay::GroupReader::new(
            file,
            report.committed_group_end,
            position,
            expected_sequence,
        )?;
        if group.doc_rev() == revision.raw() {
            let matches = match group.kind() {
                frame::KIND_TX_SHARD => {
                    let mut expected = delta::DeltaPayloadReader::new(edits)?;
                    readers_equal(&mut group, &mut expected)?
                }
                frame::KIND_CHECKPOINT => {
                    let mut expected = TableReader::new(current);
                    readers_equal(&mut group, &mut expected)?
                }
                _ => {
                    let _ = group.finish()?;
                    return Ok(false);
                }
            };
            let _ = group.finish()?;
            return Ok(matches);
        }
        let receipt = group.finish()?;
        position = receipt.end;
        expected_sequence = receipt.next_sequence;
    }
    Ok(false)
}

/// Reads the candidate table in bounded UTF-8 chunks for checkpoint equivalence.
struct TableReader<'a> {
    table: &'a PieceTable,
    offset: u64,
}

impl<'a> TableReader<'a> {
    fn new(table: &'a PieceTable) -> Self {
        Self { table, offset: 0 }
    }
}

impl Read for TableReader<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() || self.offset >= self.table.len() {
            return Ok(0);
        }
        let wanted = output
            .len()
            .min(64 * 1024)
            .min(usize::try_from(self.table.len() - self.offset).unwrap_or(usize::MAX));
        let mut end = self.offset + wanted as u64;
        while end > self.offset
            && !self
                .table
                .is_boundary(ByteOffset(end))
                .map_err(|error| io::Error::other(error.to_string()))?
        {
            end -= 1;
        }
        if end == self.offset {
            return Err(io::Error::other("checkpoint read buffer is too small"));
        }
        let bytes = self
            .table
            .read_range(ByteOffset(self.offset), ByteOffset(end))
            .map_err(|error| io::Error::other(error.to_string()))?;
        output[..bytes.len()].copy_from_slice(&bytes);
        self.offset = end;
        Ok(bytes.len())
    }
}

/// Compares logical byte streams without assuming matching `Read::read` chunk sizes.
fn readers_equal(left: &mut dyn Read, right: &mut dyn Read) -> io::Result<bool> {
    let mut left_buffer = vec![0_u8; 64 * 1024].into_boxed_slice();
    let mut right_buffer = vec![0_u8; 64 * 1024].into_boxed_slice();
    let (mut left_at, mut left_len, mut left_eof) = (0_usize, 0_usize, false);
    let (mut right_at, mut right_len, mut right_eof) = (0_usize, 0_usize, false);
    loop {
        if left_at == left_len && !left_eof {
            left_len = left.read(&mut left_buffer)?;
            left_at = 0;
            left_eof = left_len == 0;
        }
        if right_at == right_len && !right_eof {
            right_len = right.read(&mut right_buffer)?;
            right_at = 0;
            right_eof = right_len == 0;
        }
        if left_at == left_len && left_eof {
            if right_at < right_len {
                return Ok(false);
            }
            if right_eof {
                return Ok(true);
            }
            continue;
        }
        if right_at == right_len && right_eof {
            return Ok(false);
        }
        let amount = (left_len - left_at).min(right_len - right_at);
        if amount == 0 {
            continue;
        }
        if left_buffer[left_at..left_at + amount] != right_buffer[right_at..right_at + amount] {
            return Ok(false);
        }
        left_at += amount;
        right_at += amount;
    }
}
