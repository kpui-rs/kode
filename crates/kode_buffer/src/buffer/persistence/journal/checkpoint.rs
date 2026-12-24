// @author kongweiguang
#![deny(unsafe_code)]

//! Streaming checkpoint publication through an owned, identity-checked sibling file.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::ByteOffset;
use crate::DocumentRevision;
use crate::buffer::mmap_paged::FileFingerprint;
use crate::buffer::piece_table::PieceTable;

use super::frame::{
    KIND_CHECKPOINT, MAX_FRAME_PAYLOAD_BYTES, RecordHeader, TX_END, TX_START, encode_header,
    write_record,
};
use super::{buffer_to_io, invalid_data};

const CHECKPOINT_CHUNK_BYTES: u64 = 256 * 1024;
const CHECKPOINT_GROUP_ID: u64 = 1;
static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

/// Replacement seam used by production and deterministic fault-injection tests.
pub(super) type ReplaceFn<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

/// Replaces an existing journal or publishes a new one without overwriting a racer.
pub(super) fn replace_journal(target: &Path, replacement: &Path) -> io::Result<()> {
    if target.exists() {
        crate::buffer::mmap_win32::replace_file(target, replacement)
    } else {
        crate::buffer::mmap_win32::move_new_file(target, replacement)
    }
}

/// Streams a string snapshot into a new checkpoint journal.
pub(super) fn write_checkpoint_text(
    journal: &Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    text: &str,
    replace: ReplaceFn<'_>,
) -> io::Result<()> {
    write_checkpoint(journal, source, revision, ChunkSource::Text(text), replace)
}

/// Streams bounded `PieceTable` ranges into a new checkpoint journal.
pub(super) fn write_checkpoint_table(
    journal: &Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    table: &PieceTable,
    replace: ReplaceFn<'_>,
) -> io::Result<()> {
    write_checkpoint(
        journal,
        source,
        revision,
        ChunkSource::Table(table),
        replace,
    )
}

#[derive(Clone, Copy, Debug)]
enum ChunkSource<'a> {
    Text(&'a str),
    Table(&'a PieceTable),
}

impl ChunkSource<'_> {
    fn len(self) -> u64 {
        match self {
            Self::Text(text) => text.len() as u64,
            Self::Table(table) => table.len(),
        }
    }

    fn chunk(self, start: u64) -> io::Result<(Vec<u8>, bool)> {
        let total = self.len();
        if start > total {
            return Err(invalid_data("checkpoint offset exceeds the document"));
        }
        let mut end = start.saturating_add(CHECKPOINT_CHUNK_BYTES).min(total);
        match self {
            Self::Text(text) => {
                while end > start {
                    let index = usize::try_from(end)
                        .map_err(|_| invalid_data("checkpoint offset exceeds address space"))?;
                    if text.is_char_boundary(index) {
                        break;
                    }
                    end -= 1;
                }
                if end == start && start < total {
                    return Err(invalid_data("checkpoint split is not a UTF-8 boundary"));
                }
                let start_index = usize::try_from(start)
                    .map_err(|_| invalid_data("checkpoint offset exceeds address space"))?;
                let end_index = usize::try_from(end)
                    .map_err(|_| invalid_data("checkpoint offset exceeds address space"))?;
                Ok((
                    text.as_bytes()[start_index..end_index].to_vec(),
                    end == total,
                ))
            }
            Self::Table(table) => {
                while end > start && !table.is_boundary(ByteOffset(end)).map_err(buffer_to_io)? {
                    end -= 1;
                }
                if end == start && start < total {
                    return Err(invalid_data("checkpoint split is not a UTF-8 boundary"));
                }
                let bytes = table
                    .read_range(ByteOffset(start), ByteOffset(end))
                    .map_err(buffer_to_io)?;
                if std::str::from_utf8(&bytes).is_err() {
                    return Err(invalid_data("checkpoint chunk is not UTF-8"));
                }
                Ok((bytes, end == total))
            }
        }
    }
}

fn write_checkpoint(
    journal: &Path,
    source: Option<FileFingerprint>,
    revision: DocumentRevision,
    chunks: ChunkSource<'_>,
    replace: ReplaceFn<'_>,
) -> io::Result<()> {
    if let Some(parent) = journal.parent() {
        fs::create_dir_all(parent)?;
    }
    super::ensure_compatible_journal(journal)?;
    let mut temporary = TempJournal::create(journal)?;
    {
        let file = temporary.file_mut()?;
        file.write_all(&encode_header(source))?;
        write_checkpoint_group(file, revision, chunks)?;
    }
    temporary.publish(journal, replace)
}

fn write_checkpoint_group<W: Write>(
    writer: &mut W,
    revision: DocumentRevision,
    chunks: ChunkSource<'_>,
) -> io::Result<()> {
    let mut offset = 0_u64;
    let mut shard_index = 0_u32;
    let mut journal_seq = 1_u64;
    loop {
        let (payload, last) = chunks.chunk(offset)?;
        let payload_len = u64::try_from(payload.len())
            .map_err(|_| invalid_data("checkpoint chunk exceeds u64"))?;
        if payload_len > MAX_FRAME_PAYLOAD_BYTES {
            return Err(invalid_data("checkpoint chunk exceeds the frame ceiling"));
        }
        let mut tx_flags = 0_u8;
        if shard_index == 0 {
            tx_flags |= TX_START;
        }
        if last {
            tx_flags |= TX_END;
        }
        let header = RecordHeader {
            record_kind: KIND_CHECKPOINT,
            tx_flags,
            journal_seq,
            doc_rev: revision.raw(),
            tx_group_id: CHECKPOINT_GROUP_ID,
            shard_index,
            payload_len,
        };
        write_record(writer, &header, &payload)?;
        if last {
            return Ok(());
        }
        if payload.is_empty() {
            return Err(invalid_data("checkpoint chunk made no progress"));
        }
        offset = offset
            .checked_add(payload_len)
            .ok_or_else(|| invalid_data("checkpoint offset overflow"))?;
        shard_index = shard_index
            .checked_add(1)
            .ok_or_else(|| invalid_data("checkpoint shard index overflow"))?;
        journal_seq = journal_seq
            .checked_add(1)
            .ok_or_else(|| invalid_data("checkpoint sequence overflow"))?;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileIdentity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(windows)]
    volume_serial: u64,
    #[cfg(windows)]
    file_index: u64,
}

#[derive(Debug)]
struct TempJournal {
    path: PathBuf,
    file: Option<File>,
    identity: FileIdentity,
    armed: bool,
}

impl TempJournal {
    fn create(journal: &Path) -> io::Result<Self> {
        let parent = journal
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "journal has no parent"))?;
        let name = journal.file_name().unwrap_or_default().to_string_lossy();
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(
            ".{name}.kode-j03-{}-{serial}.tmp",
            std::process::id()
        ));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        let identity = match identity_of_path(&path) {
            Ok(identity) => identity,
            Err(error) => {
                drop(file);
                let _ = fs::remove_file(&path);
                return Err(error);
            }
        };
        Ok(Self {
            path,
            file: Some(file),
            identity,
            armed: true,
        })
    }

    fn file_mut(&mut self) -> io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("checkpoint temporary file is already closed"))
    }

    fn publish(mut self, target: &Path, replace: ReplaceFn<'_>) -> io::Result<()> {
        if let Some(file) = self.file.take() {
            file.sync_all()?;
        }
        if identity_of_path(&self.path)? != self.identity {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "checkpoint temporary file identity changed before publication",
            ));
        }
        replace(target, &self.path)?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for TempJournal {
    fn drop(&mut self) {
        self.file.take();
        if !self.armed {
            return;
        }
        if let Ok(current) = identity_of_path(&self.path)
            && current == self.identity
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(unix)]
fn identity_of_path(path: &Path) -> io::Result<FileIdentity> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(path)?;
    Ok(FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    })
}

#[cfg(windows)]
fn identity_of_path(path: &Path) -> io::Result<FileIdentity> {
    let native = crate::buffer::mmap_win32::NativeFile::open(path)?;
    let fingerprint = native.fingerprint();
    Ok(FileIdentity {
        volume_serial: fingerprint.volume_serial,
        file_index: fingerprint.file_index,
    })
}

#[cfg(not(any(unix, windows)))]
fn identity_of_path(path: &Path) -> io::Result<FileIdentity> {
    let _ = fs::metadata(path)?;
    Ok(FileIdentity {})
}
