// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical byte encoding and saved-file adoption for save sessions.

use std::fs::File;
#[cfg(not(any(windows, unix)))]
use std::io::Read;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use crate::buffer::TextEncoding;
use crate::buffer::mmap_paged::{self, FNV_OFFSET, FileFingerprint, fnv1a_update};
use crate::buffer::piece_table::PieceTable;
use crate::buffer::source::{BackingSource, SliceSource};
use crate::{BufferError, ByteOffset, SourceConsistencyPolicy};

use super::owned_temp::OwnedTempFile;
use super::streaming_decode::{StreamingDecoder, bom_len, source_bom_len};
use super::{SaveFaultPoint, SaveHooks, SaveSession};

const SAVE_CHUNK_BYTES: u64 = 64 * 1024;

/// Streaming content identity captured while writing or reopening a saved file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EncodedFile {
    pub(crate) hash: u64,
    pub(crate) length: u64,
}

/// Writes and durably flushes an already-created owned sibling temporary file.
pub(super) fn write_and_flush(
    session: &SaveSession,
    hooks: &dyn SaveHooks,
    temporary: &mut OwnedTempFile,
) -> Result<EncodedFile, BufferError> {
    if hooks.fail_at(SaveFaultPoint::BeforeWrite) {
        return Err(BufferError::IoFailure);
    }
    let mut digest = EncodedFile {
        hash: FNV_OFFSET,
        length: 0,
    };
    write_bom(
        temporary.file_mut()?,
        session.metadata.encoding,
        session.metadata.has_bom,
        &mut digest,
    )?;
    let mut start = 0_u64;
    while start < session.table.len() {
        let mut end = (start + SAVE_CHUNK_BYTES).min(session.table.len());
        while end > start && !session.table.is_boundary(ByteOffset(end))? {
            end -= 1;
        }
        if end == start {
            return Err(BufferError::InvalidUtf8Boundary {
                offset: ByteOffset(start),
            });
        }
        let bytes = session
            .table
            .read_range(ByteOffset(start), ByteOffset(end))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| BufferError::InvalidText)?;
        write_encoded(
            temporary.file_mut()?,
            text,
            &bytes,
            session.metadata.encoding,
            &mut digest,
        )?;
        start = end;
    }
    temporary
        .file_mut()?
        .flush()
        .map_err(|_| BufferError::IoFailure)?;
    crate::buffer::mmap_win32::flush_file(temporary.file()?).map_err(|_| BufferError::IoFailure)?;
    Ok(digest)
}

/// Writes and hashes the selected byte-order mark without changing its presence.
fn write_bom(
    file: &mut File,
    encoding: TextEncoding,
    has_bom: bool,
    digest: &mut EncodedFile,
) -> Result<(), BufferError> {
    if !has_bom {
        return Ok(());
    }
    let bom: &[u8] = match encoding {
        TextEncoding::Utf8 => &[0xef, 0xbb, 0xbf],
        TextEncoding::Utf16Le => &[0xff, 0xfe],
        TextEncoding::Utf16Be => &[0xfe, 0xff],
        TextEncoding::Gbk | TextEncoding::Gb18030 | TextEncoding::ShiftJis => &[],
    };
    write_counted(file, bom, digest)
}

/// Encodes UTF-8, UTF-16, or a legacy code page while rejecting lossy conversions.
fn write_encoded(
    file: &mut File,
    text: &str,
    utf8: &[u8],
    encoding: TextEncoding,
    digest: &mut EncodedFile,
) -> Result<(), BufferError> {
    match encoding {
        TextEncoding::Utf8 => write_counted(file, utf8, digest),
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            for unit in text.encode_utf16() {
                let bytes = if encoding == TextEncoding::Utf16Le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                write_counted(file, &bytes, digest)?;
            }
            Ok(())
        }
        TextEncoding::Gbk | TextEncoding::Gb18030 | TextEncoding::ShiftJis => {
            let encoded = encoding_descriptor(encoding).encode(text);
            if encoded.2 {
                return Err(BufferError::UnmappableCharacter);
            }
            write_counted(file, &encoded.0, digest)
        }
    }
}

/// Selects an `encoding_rs` descriptor for one supported legacy code page.
fn encoding_descriptor(encoding: TextEncoding) -> &'static encoding_rs::Encoding {
    match encoding {
        TextEncoding::Gbk => encoding_rs::GBK,
        TextEncoding::Gb18030 => encoding_rs::GB18030,
        TextEncoding::ShiftJis => encoding_rs::SHIFT_JIS,
        _ => encoding_rs::UTF_8,
    }
}

/// Writes bytes and updates a streaming FNV digest for ambiguous replacement reconciliation.
fn write_counted(
    file: &mut File,
    bytes: &[u8],
    digest: &mut EncodedFile,
) -> Result<(), BufferError> {
    file.write_all(bytes).map_err(|_| BufferError::IoFailure)?;
    digest.hash = fnv1a_update(digest.hash, bytes);
    digest.length = digest.length.saturating_add(bytes.len() as u64);
    Ok(())
}

/// Hashes a file in bounded chunks for post-publication reconciliation.
pub(crate) fn file_hash(path: &Path) -> Option<EncodedFile> {
    file_hash_open(&File::open(path).ok()?)
}

/// Hashes from offset zero through the exact handle used for baseline verification.
pub(crate) fn file_hash_open(file: &File) -> Option<EncodedFile> {
    let length = file.metadata().ok()?.len();
    let mut digest = EncodedFile {
        hash: FNV_OFFSET,
        length: 0,
    };
    let mut offset = 0_u64;
    let mut bytes = vec![0_u8; 64 * 1024];
    while offset < length {
        let wanted = bytes
            .len()
            .min(usize::try_from(length - offset).unwrap_or(usize::MAX));
        let count = read_positional(file, offset, &mut bytes[..wanted]).ok()?;
        if count == 0 {
            return None;
        }
        digest.hash = fnv1a_update(digest.hash, &bytes[..count]);
        digest.length = digest.length.saturating_add(count as u64);
        offset += count as u64;
    }
    Some(digest)
}

#[cfg(windows)]
fn read_positional(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
}

#[cfg(unix)]
fn read_positional(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

#[cfg(not(any(windows, unix)))]
fn read_positional(file: &File, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
    use std::io::{Seek, SeekFrom};

    let mut clone = file.try_clone()?;
    clone.seek(SeekFrom::Start(offset))?;
    clone.read(buffer)
}

/// Decodes an already verified file handle into a canonical UTF-8 piece table.
pub(crate) fn table_from_handle(
    file: &File,
    encoding: TextEncoding,
    has_bom: bool,
) -> io::Result<PieceTable> {
    let mut reader =
        StreamingDecoder::new(file.try_clone()?, encoding, bom_len(encoding, has_bom))?;
    let mut table = PieceTable::new();
    table
        .replace_from_reader(ByteOffset::ZERO, ByteOffset::ZERO, &mut reader)
        .map_err(io::Error::other)?;
    Ok(table)
}

/// Returns the saved file as a piece table with its fingerprint and actual backing policy.
pub(crate) fn table_from_saved_file(
    path: &Path,
    encoding: TextEncoding,
    has_bom: bool,
    strategy: crate::BufferStrategy,
    preferred_policy: SourceConsistencyPolicy,
) -> io::Result<(PieceTable, FileFingerprint, SourceConsistencyPolicy)> {
    if strategy == crate::BufferStrategy::PagedReadOnlyMmap
        && encoding == TextEncoding::Utf8
        && preferred_policy != SourceConsistencyPolicy::OwnedMemory
    {
        let (source, fingerprint) =
            mmap_paged::open_paged_source_with_policy(path, preferred_policy)?;
        let source_len = source.len();
        let skip = source_bom_len(source.as_ref(), encoding, has_bom)?;
        let source: Arc<dyn BackingSource> = if skip == 0 {
            source
        } else {
            Arc::new(SliceSource::new(
                source,
                skip,
                source_len.saturating_sub(skip),
            )?)
        };
        let policy = source.consistency_policy();
        return Ok((PieceTable::from_source(source)?, fingerprint, policy));
    }
    let file = File::open(path)?;
    let before = crate::buffer::mmap_win32::fingerprint_open_file(&file)?;
    let mut reader = StreamingDecoder::new(file, encoding, bom_len(encoding, has_bom))?;
    let mut table = PieceTable::new();
    table
        .replace_from_reader(ByteOffset::ZERO, ByteOffset::ZERO, &mut reader)
        .map_err(io::Error::other)?;
    let after = crate::buffer::mmap_win32::fingerprint_open_file(reader.file())?;
    if before != after {
        return Err(io::Error::other("saved file changed while being adopted"));
    }
    Ok((table, after, SourceConsistencyPolicy::OwnedMemory))
}
