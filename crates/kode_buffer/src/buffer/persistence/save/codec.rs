// @author kongweiguang

//! Canonical byte encoding and saved-file adoption for save sessions.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

use crate::buffer::TextEncoding;
use crate::buffer::mmap_paged::{self, FileFingerprint};
use crate::buffer::piece_table::PieceTable;
use crate::buffer::source::{BackingSource, FileSource, SliceSource};
use crate::{BufferError, ByteOffset};

use super::{SaveFaultPoint, SaveHooks, SaveSession};

const SAVE_CHUNK_BYTES: u64 = 64 * 1024;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

#[derive(Clone, Copy, Debug)]
pub(super) struct EncodedFile {
    pub(super) hash: u64,
    pub(super) length: u64,
}

/// Writes and durably flushes a unique sibling temporary file.
pub(super) fn write_and_flush(
    session: &SaveSession,
    hooks: &dyn SaveHooks,
    temporary: &Path,
) -> Result<EncodedFile, BufferError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)
        .map_err(|_| BufferError::IoFailure)?;
    if hooks.fail_at(SaveFaultPoint::BeforeWrite) {
        return Err(BufferError::IoFailure);
    }
    let mut digest = EncodedFile {
        hash: FNV_OFFSET,
        length: 0,
    };
    write_bom(
        &mut file,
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
            &mut file,
            text,
            &bytes,
            session.metadata.encoding,
            &mut digest,
        )?;
        start = end;
    }
    file.flush().map_err(|_| BufferError::IoFailure)?;
    crate::buffer::mmap_win32::flush_file(&file).map_err(|_| BufferError::IoFailure)?;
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
    digest.hash = fnv64_update(digest.hash, bytes);
    digest.length = digest.length.saturating_add(bytes.len() as u64);
    Ok(())
}

/// Hashes a file in bounded chunks for post-publication reconciliation.
pub(super) fn file_hash(path: &Path) -> Option<EncodedFile> {
    let mut file = File::open(path).ok()?;
    let mut digest = EncodedFile {
        hash: FNV_OFFSET,
        length: 0,
    };
    let mut bytes = vec![0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut bytes).ok()?;
        if count == 0 {
            return Some(digest);
        }
        digest.hash = fnv64_update(digest.hash, &bytes[..count]);
        digest.length = digest.length.saturating_add(count as u64);
    }
}

/// Returns the saved file as a piece table with its new source fingerprint.
pub(super) fn table_from_saved_file(
    path: &Path,
    encoding: TextEncoding,
    has_bom: bool,
    strategy: crate::BufferStrategy,
) -> std::io::Result<(PieceTable, FileFingerprint)> {
    let metadata = fs::metadata(path)?;
    let fingerprint = crate::buffer::persistence::file_fingerprint(path, metadata.len())?;
    if encoding == TextEncoding::Utf8 {
        let (source, _) = if strategy == crate::BufferStrategy::PagedReadOnlyMmap {
            mmap_paged::open_paged_source(path)?
        } else {
            (
                Arc::new(FileSource::open(path)?) as Arc<dyn BackingSource>,
                fingerprint,
            )
        };
        let skip = if has_bom { 3 } else { 0 };
        let source: Arc<dyn BackingSource> = if skip == 0 {
            source
        } else {
            Arc::new(SliceSource::new(
                source,
                skip,
                metadata.len().saturating_sub(skip),
            )?)
        };
        return Ok((PieceTable::from_source(source)?, fingerprint));
    }
    let raw = fs::read(path)?;
    let skip = if has_bom && matches!(encoding, TextEncoding::Utf16Le | TextEncoding::Utf16Be) {
        2
    } else {
        0
    };
    let payload = raw.get(skip..).unwrap_or_default();
    let (text, had_errors) = decode_payload(payload, encoding);
    if had_errors {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "saved file could not be decoded without loss",
        ));
    }
    Ok((PieceTable::from_text(&text)?, fingerprint))
}

/// Decodes a saved non-UTF-8 payload using the same codec used by the writer.
fn decode_payload(payload: &[u8], encoding: TextEncoding) -> (String, bool) {
    let decoder = match encoding {
        TextEncoding::Utf8 => encoding_rs::UTF_8,
        TextEncoding::Utf16Le => encoding_rs::UTF_16LE,
        TextEncoding::Utf16Be => encoding_rs::UTF_16BE,
        TextEncoding::Gbk => encoding_rs::GBK,
        TextEncoding::Gb18030 => encoding_rs::GB18030,
        TextEncoding::ShiftJis => encoding_rs::SHIFT_JIS,
    };
    let (text, errors) = decoder.decode_without_bom_handling(payload);
    (text.into_owned(), errors)
}

/// Updates FNV-1a over a byte slice while preserving the supplied running digest.
fn fnv64_update(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |current, byte| {
        (current ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}
