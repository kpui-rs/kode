// @author kongweiguang
#![deny(unsafe_code)]

//! Pure-safe read policy, source trait forwarding, and identity capture for the Win32 adapter.

use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::{Arc, TryLockError};
use std::thread;

use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;

use super::mmap_win32::{NativeFile, OwnedHandle, ReadSlot, ReadSlotState};
use crate::PieceSummary;
use crate::buffer::index::{MAX_POSITIONAL_READ_BYTES, ProgressiveSparseIndex};
use crate::buffer::mmap_paged::{FNV_OFFSET, FileFingerprint, fnv1a_update, mix_mutation_stamp};
use crate::buffer::source::{
    BackingSource, ReadCancellation, ReadClass, SourceConsistencyPolicy, summarize_source,
};

impl std::fmt::Debug for ReadSlotState {
    /// Formats slot metadata without exposing its scratch bytes.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReadSlotState")
            .field("buffer_bytes", &self.buffer.len())
            .finish_non_exhaustive()
    }
}

impl NativeFile {
    /// Returns the file identity and size fingerprint captured from the open handle.
    #[must_use]
    pub(crate) const fn fingerprint(&self) -> FileFingerprint {
        self.fingerprint
    }

    /// Opens a stable handle or falls back to live read-only on sharing violation.
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        match Self::open_with_policy(path, SourceConsistencyPolicy::StableHandle) {
            Ok(source) => Ok(source),
            Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => {
                Self::open_with_policy(path, SourceConsistencyPolicy::LiveReadOnly)
            }
            Err(error) => Err(error),
        }
    }

    /// Selects a reserved slot and waits for its prior request to finish before reuse.
    fn read_with_class(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
        cancellation: Option<&ReadCancellation>,
    ) -> io::Result<usize> {
        if offset >= self.length || destination.is_empty() {
            return Ok(0);
        }
        if cancellation.is_some_and(ReadCancellation::is_cancelled) {
            return Err(io::Error::new(
                ErrorKind::Interrupted,
                "positional read cancelled",
            ));
        }
        let candidates: [usize; 2] = match class {
            ReadClass::Background => [0, 1],
            ReadClass::Interactive => [2, 3],
        };
        loop {
            for index in candidates {
                let slot = &self.slots[index];
                match slot.state.try_lock() {
                    Ok(state) => {
                        return self.read_in_slot(slot, state, offset, destination, cancellation);
                    }
                    Err(TryLockError::Poisoned(_)) => {
                        return Err(io::Error::other("overlapped read slot poisoned"));
                    }
                    Err(TryLockError::WouldBlock) => {}
                }
            }
            thread::yield_now();
        }
    }
}

impl BackingSource for NativeFile {
    /// Returns the stable file length captured at open time.
    fn len(&self) -> u64 {
        self.length
    }

    /// Copies at most one 256 KiB interactive positional read.
    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
        self.read_with_class(offset, destination, ReadClass::Interactive, None)
    }

    /// Copies a bounded positional range using the requested slot reservation.
    fn read_at_with_class(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
    ) -> io::Result<usize> {
        self.read_with_class(offset, destination, class, None)
    }

    /// Copies a bounded range and drains cancelled I/O before returning its buffer.
    fn read_at_cancellable(
        &self,
        offset: u64,
        destination: &mut [u8],
        class: ReadClass,
        cancellation: &ReadCancellation,
    ) -> io::Result<usize> {
        self.read_with_class(offset, destination, class, Some(cancellation))
    }

    /// Returns an exact summary, a bounded local summary, or an index-pending placeholder.
    fn summarize(&self, start: u64, end: u64) -> io::Result<PieceSummary> {
        if start > end || end > self.length {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "summary range out of bounds",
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

    /// Checks the UTF-8 continuation-byte boundary at one source offset.
    fn is_boundary(&self, offset: u64) -> io::Result<bool> {
        if offset > self.length {
            return Ok(false);
        }
        if offset == 0 || offset == self.length {
            return Ok(true);
        }
        let mut byte = [0_u8; 1];
        if self.read_at(offset, &mut byte)? == 0 {
            return Ok(false);
        }
        Ok(byte[0] & 0b1100_0000 != 0b1000_0000)
    }

    /// Returns the consistency mode captured when the handle was opened.
    fn consistency_policy(&self) -> SourceConsistencyPolicy {
        self.policy
    }

    /// Returns the progressive index attached to this file source.
    fn progressive_index(&self) -> Option<Arc<ProgressiveSparseIndex>> {
        self.index.as_ref().map(Arc::clone)
    }
}

/// Hashes a small source through its own handle so identity and digest stay paired.
pub(crate) fn hash_small_source(source: &NativeFile) -> io::Result<u64> {
    let mut hash = FNV_OFFSET;
    let mut offset = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    while offset < source.length {
        let wanted = usize::try_from((source.length - offset).min(buffer.len() as u64))
            .map_err(|_| io::Error::other("small source window does not fit"))?;
        let count = source.read_at(offset, &mut buffer[..wanted])?;
        if count == 0 {
            return Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "small source ended while hashing",
            ));
        }
        hash = fnv1a_update(hash, &buffer[..count]);
        offset += count as u64;
    }
    Ok(hash)
}

impl NativeFile {
    /// Transfers an existing verified file handle without a close/reopen window.
    pub(crate) fn from_file(file: File, policy: SourceConsistencyPolicy) -> io::Result<Self> {
        use std::os::windows::io::IntoRawHandle;

        Self::from_owned_handle(OwnedHandle(file.into_raw_handle() as isize), policy)
    }

    /// Builds overlapped read state around one already-owned handle.
    pub(crate) fn from_owned_handle(
        handle: OwnedHandle,
        policy: SourceConsistencyPolicy,
    ) -> io::Result<Self> {
        let info = super::mmap_win32::query_information(
            handle.0 as windows_sys::Win32::Foundation::HANDLE,
        )?;
        let length = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
        let fingerprint = super::mmap_win32_helpers::fingerprint_from_info(&info, length);
        let slots = (0..4)
            .map(|_| ReadSlot::new())
            .collect::<io::Result<Vec<_>>>()?;
        let index = if policy != SourceConsistencyPolicy::OwnedMemory {
            Some(Arc::new(ProgressiveSparseIndex::new(length)?))
        } else {
            None
        };
        let mut source = Self {
            handle,
            length,
            fingerprint,
            policy,
            slots,
            index,
        };
        let digest = hash_small_source(&source)?;
        let after = super::mmap_win32::query_information(
            source.handle.0 as windows_sys::Win32::Foundation::HANDLE,
        )?;
        if !super::mmap_win32_helpers::same_mutation(&info, &after) {
            return Err(io::Error::other("file changed while opening"));
        }
        source.fingerprint.last_write_time =
            mix_mutation_stamp(source.fingerprint.last_write_time, digest);
        Ok(source)
    }
}

/// Returns raw physical identity through one open handle.
pub(crate) fn fingerprint_file(file: &File) -> io::Result<FileFingerprint> {
    use std::os::windows::io::AsRawHandle;

    let info = super::mmap_win32::query_information(
        file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE
    )?;
    let length = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    Ok(super::mmap_win32_helpers::fingerprint_from_info(
        &info, length,
    ))
}

/// Hashes every byte through the same handle used for identity verification.
pub(crate) fn fingerprint_path(path: &Path) -> io::Result<FileFingerprint> {
    fingerprint_open_file(&File::open(path)?)
}

/// Captures identity and content digest from one supplied handle.
pub(crate) fn fingerprint_open_file(file: &File) -> io::Result<FileFingerprint> {
    let fingerprint = fingerprint_file(file)?;
    let digest = hash_file(file, fingerprint.file_size)?;
    let after = fingerprint_file(file)?;
    if fingerprint.file_size != after.file_size
        || fingerprint.last_write_time != after.last_write_time
        || fingerprint.volume_serial != after.volume_serial
        || fingerprint.file_index != after.file_index
    {
        return Err(io::Error::other("file changed while fingerprinting"));
    }
    Ok(FileFingerprint {
        last_write_time: mix_mutation_stamp(fingerprint.last_write_time, digest),
        ..fingerprint
    })
}

/// Streams a digest with positional reads and a fixed-size buffer.
fn hash_file(file: &File, length: u64) -> io::Result<u64> {
    use std::os::windows::fs::FileExt;

    let mut hash = FNV_OFFSET;
    let mut offset = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    while offset < length {
        let wanted = buffer
            .len()
            .min(usize::try_from(length - offset).unwrap_or(usize::MAX));
        let count = file.seek_read(&mut buffer[..wanted], offset)?;
        if count == 0 {
            return Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "file ended while hashing its fingerprint",
            ));
        }
        hash = fnv1a_update(hash, &buffer[..count]);
        offset += count as u64;
    }
    Ok(hash)
}

/// Returns the hard-link count recorded by the file system.
pub(crate) fn hardlink_count(path: &Path) -> io::Result<u32> {
    use std::os::windows::io::AsRawHandle;

    let file = File::open(path)?;
    Ok(super::mmap_win32::query_information(
        file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE
    )?
    .nNumberOfLinks)
}

/// Returns a content-strengthened identity for a path.
pub(crate) fn fingerprint(path: &Path) -> io::Result<FileFingerprint> {
    fingerprint_path(path)
}

/// Returns the raw physical identity of an open file without hashing its contents.
pub(crate) fn fingerprint_of_file(file: &File) -> io::Result<FileFingerprint> {
    fingerprint_file(file)
}

/// Returns whether a path has more than one hard link.
///
/// Atomic replacement publishes a new identity and therefore breaks hardlink sharing.
pub(crate) fn has_multiple_hardlinks(path: &Path) -> Option<bool> {
    hardlink_count(path).ok().map(|count| count > 1)
}

/// Replaces an existing target through `ReplaceFileW` with pre/post identity verification.
pub(crate) fn replace_file(
    target: &Path,
    replacement: &Path,
    expected_target_identity: Option<FileFingerprint>,
) -> io::Result<Option<std::path::PathBuf>> {
    crate::buffer::mmap_paged::verify_target_identity(target, expected_target_identity)?;
    let backup = crate::buffer::mmap_paged::controlled_backup_path(target);
    if let Err(error) = super::mmap_win32::replace_file_raw(target, replacement, &backup) {
        return if backup.exists() {
            Err(crate::buffer::mmap_paged::recovery_required_error())
        } else {
            Err(error)
        };
    }
    let verified = expected_target_identity
        .map(|expected| fingerprint(&backup).is_ok_and(|actual| actual == expected))
        .unwrap_or(true);
    if !verified {
        return Err(crate::buffer::mmap_paged::recovery_required_error());
    }
    Ok(Some(backup))
}

/// Packs an aligned `FILE_RENAME_INFO` buffer using safe byte writes for `FileRenameInfoEx`.
pub(super) fn build_rename_info_buffer(
    target: &Path,
    replace_if_exists: bool,
) -> io::Result<(Vec<u64>, u32)> {
    use windows_sys::Win32::Storage::FileSystem::FILE_RENAME_INFO;

    const FILE_RENAME_FLAG_REPLACE_IF_EXISTS: u32 = 0x0000_0001;
    const FILE_RENAME_FLAG_POSIX_SEMANTICS: u32 = 0x0000_0002;
    const {
        assert!(align_of::<FILE_RENAME_INFO>() <= align_of::<u64>());
    }
    let units = rename_target_wide(target)?;
    let name_bytes = units
        .len()
        .checked_mul(size_of::<u16>())
        .filter(|&len| len > 0)
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "invalid rename target path"))?;
    let name_len = u32::try_from(name_bytes)
        .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "rename target path too long"))?;
    let header_offset = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    // `kernelbase.dll` scans `FileName` as a NUL-terminated UTF-16 string even though
    // `FileNameLength` is explicit; without a trailing NUL inside `dwBufferSize`, lengths
    // where `(header_offset + name_bytes) % 8 == 0` read past the `Vec<u64>` allocation.
    let total_bytes = header_offset
        .checked_add(name_bytes)
        .and_then(|len| len.checked_add(size_of::<u16>()))
        .map(|len| len.max(size_of::<FILE_RENAME_INFO>()))
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "rename target path too long"))?;
    let total_u32 = u32::try_from(total_bytes)
        .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "rename target path too long"))?;
    let mut buffer = vec![0_u64; total_bytes.div_ceil(size_of::<u64>())];
    let flags = if replace_if_exists {
        FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS
    } else {
        FILE_RENAME_FLAG_POSIX_SEMANTICS
    };
    let flags_bytes = flags.to_ne_bytes();
    let name_len_offset = std::mem::offset_of!(FILE_RENAME_INFO, FileNameLength);
    let name_len_bytes = name_len.to_ne_bytes();
    let mut write_at = |offset: usize, src: &[u8]| {
        for (idx, byte) in src.iter().copied().enumerate() {
            let byte_pos = offset + idx;
            let word = &mut buffer[byte_pos / 8];
            let shift = (byte_pos % 8) * 8;
            *word = (*word & !(0xff_u64 << shift)) | (u64::from(byte) << shift);
        }
    };
    write_at(0, &flags_bytes);
    write_at(name_len_offset, &name_len_bytes);
    for (i, unit) in units.iter().enumerate() {
        write_at(header_offset + i * 2, &unit.to_ne_bytes());
    }
    Ok((buffer, total_u32))
}

/// Converts a Windows rename target path to backslash-separated verbatim form for `FileRenameInfo*`.
///
/// `SetFileInformationByHandle` requires `\` separators and a `\\?\` (or `\\?\UNC\`) prefix for
/// full paths with `RootDirectory == NULL` (including paths longer than `MAX_PATH`); embedded
/// NUL code units are rejected before packing the NUL-terminated `FileName` buffer.
fn rename_target_wide(target: &Path) -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    let mut units: Vec<u16> = target.as_os_str().encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "rename target path contains an embedded NUL",
        ));
    }
    for unit in &mut units {
        if *unit == u16::from(b'/') {
            *unit = u16::from(b'\\');
        }
    }
    let bs = u16::from(b'\\');
    let q = u16::from(b'?');
    let colon = u16::from(b':');
    if units.starts_with(&[bs, bs, q, bs]) {
        return Ok(units);
    }
    if units.starts_with(&[bs, bs]) {
        let mut out = vec![
            bs,
            bs,
            q,
            bs,
            u16::from(b'U'),
            u16::from(b'N'),
            u16::from(b'C'),
            bs,
        ];
        out.extend_from_slice(&units[2..]);
        return Ok(out);
    }
    let is_drive = units.len() >= 3
        && units[1] == colon
        && units[2] == bs
        && u8::try_from(units[0]).is_ok_and(|byte| byte.is_ascii_alphabetic());
    if is_drive {
        let mut out = vec![bs, bs, q, bs];
        out.extend_from_slice(&units);
        return Ok(out);
    }
    Ok(units)
}
