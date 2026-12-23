// @author kongweiguang
#![allow(
    unsafe_code,
    reason = "Win32 file and mapping handles are confined to this copied-read adapter"
)]

//! Narrow Win32 handle boundary. Mapped addresses are never dereferenced by this crate.

#[cfg(windows)]
mod platform {
    use std::io::{self, Read, Seek, SeekFrom};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FlushFileBuffers,
        GetFileInformationByHandle, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        OPEN_EXISTING, ReplaceFileW,
    };
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        PAGE_READONLY, UnmapViewOfFile,
    };

    use crate::PieceSummary;
    use crate::buffer::mmap_paged::FileFingerprint;
    use crate::buffer::source::BackingSource;

    #[derive(Debug)]
    struct OwnedHandle(isize);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: The handle was returned by a successful Win32 open/create call and this guard closes it once.
                unsafe {
                    CloseHandle(self.0 as HANDLE);
                }
            }
        }
    }

    /// Shared-read file handle with copied range access and a read-only mapping factory.
    #[derive(Debug)]
    pub(crate) struct NativeFile {
        handle: OwnedHandle,
        file: Mutex<std::fs::File>,
        length: u64,
        fingerprint: FileFingerprint,
    }

    impl NativeFile {
        /// Opens the path with read, write, and delete sharing so external replacement remains observable.
        pub(crate) fn open(path: &Path) -> io::Result<Self> {
            let wide = wide_path(path);
            // SAFETY: `wide` is NUL-terminated and all optional pointers are null as required by CreateFileW.
            let raw = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ | FILE_READ_ATTRIBUTES,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    std::ptr::null_mut(),
                )
            };
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let handle = OwnedHandle(raw as isize);
            let info = query_information(handle.0 as HANDLE)?;
            let length = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
            let fingerprint = fingerprint_from_info(&info, length);
            let file = std::fs::File::open(path)?;
            Ok(Self {
                handle,
                file: Mutex::new(file),
                length,
                fingerprint,
            })
        }

        /// Returns the captured file identity and size fingerprint.
        #[must_use]
        pub(crate) const fn fingerprint(&self) -> FileFingerprint {
            self.fingerprint
        }

        fn map_window(&self, offset: u64, length: usize) -> io::Result<MappedWindow> {
            // SAFETY: The file handle is live; null pointers request unnamed mapping and default attributes.
            let raw_mapping = unsafe {
                CreateFileMappingW(
                    self.handle.0 as HANDLE,
                    std::ptr::null(),
                    PAGE_READONLY,
                    0,
                    0,
                    std::ptr::null(),
                )
            };
            if raw_mapping.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mapping = OwnedHandle(raw_mapping as isize);
            let granularity = 64 * 1024_u64;
            let aligned = offset / granularity * granularity;
            let delta = usize::try_from(offset - aligned)
                .map_err(|_| io::Error::other("mapping offset is too large"))?;
            let view_length = length
                .checked_add(delta)
                .ok_or_else(|| io::Error::other("mapping length overflow"))?;
            let high = (aligned >> 32) as u32;
            let low = aligned as u32;
            // SAFETY: `mapping` is live, the aligned offset and bounded size describe a read-only view, and the pointer is only stored for unmapping.
            let view = unsafe {
                MapViewOfFile(mapping.0 as HANDLE, FILE_MAP_READ, high, low, view_length)
            };
            if view.Value.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(MappedWindow {
                view,
                _mapping: mapping,
            })
        }
    }

    impl BackingSource for NativeFile {
        fn len(&self) -> u64 {
            self.length
        }

        fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
            if offset >= self.length || destination.is_empty() {
                return Ok(0);
            }
            let amount = destination
                .len()
                .min(4 * 1024 * 1024)
                .min((self.length - offset) as usize);
            let _view = self.map_window(offset, amount)?;
            let mut file = self
                .file
                .lock()
                .map_err(|_| io::Error::other("Win32 file read lock poisoned"))?;
            file.seek(SeekFrom::Start(offset))?;
            file.read(&mut destination[..amount])
        }

        fn summarize(&self, start: u64, end: u64) -> io::Result<PieceSummary> {
            if start > end || end > self.length {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "summary range out of bounds",
                ));
            }
            let mut summary = PieceSummary::empty();
            let mut cursor = start;
            let mut bytes = vec![0_u8; 4096];
            while cursor < end {
                let mut amount = (end - cursor).min(bytes.len() as u64) as usize;
                while amount > 0
                    && cursor + (amount as u64) < end
                    && !self.is_boundary(cursor + amount as u64)?
                {
                    amount -= 1;
                }
                if amount == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid UTF-8 source boundary",
                    ));
                }
                let count = self.read_at(cursor, &mut bytes[..amount])?;
                if count != amount {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "file changed during read",
                    ));
                }
                let text = std::str::from_utf8(&bytes[..count]).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid UTF-8 source")
                })?;
                summary = summary.combine(PieceSummary::from_utf8(text));
                cursor += count as u64;
            }
            Ok(summary)
        }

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
    }

    struct MappedWindow {
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        _mapping: OwnedHandle,
    }

    impl Drop for MappedWindow {
        fn drop(&mut self) {
            if !self.view.Value.is_null() {
                // SAFETY: `view` came from MapViewOfFile and is released exactly once before its mapping handle drops.
                unsafe {
                    UnmapViewOfFile(self.view);
                }
            }
        }
    }

    pub(crate) fn flush_file(file: &std::fs::File) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: The raw handle remains owned by `file` for this synchronous call.
        let result = unsafe { FlushFileBuffers(file.as_raw_handle() as HANDLE) };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(crate) fn replace_file(target: &Path, replacement: &Path) -> io::Result<()> {
        let target = wide_path(target);
        let replacement = wide_path(replacement);
        // SAFETY: Both paths are NUL-terminated and valid for the duration of the call; optional paths are null.
        let result = unsafe {
            ReplaceFileW(
                target.as_ptr(),
                replacement.as_ptr(),
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(crate) fn move_new_file(target: &Path, replacement: &Path) -> io::Result<()> {
        let target = wide_path(target);
        let replacement = wide_path(replacement);
        // SAFETY: Both paths are NUL-terminated and valid for the duration of the call.
        let result = unsafe {
            MoveFileExW(
                replacement.as_ptr(),
                target.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(crate) fn fingerprint(path: &Path) -> io::Result<FileFingerprint> {
        Ok(NativeFile::open(path)?.fingerprint())
    }

    fn query_information(handle: HANDLE) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        // SAFETY: `BY_HANDLE_FILE_INFORMATION` is a plain Win32 output structure and zero is a valid initialization state.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is a valid writable output buffer and `handle` is open.
        let result = unsafe { GetFileInformationByHandle(handle, &mut info) };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(info)
        }
    }

    fn fingerprint_from_info(info: &BY_HANDLE_FILE_INFORMATION, file_size: u64) -> FileFingerprint {
        FileFingerprint {
            volume_serial: u64::from(info.dwVolumeSerialNumber),
            file_index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
            file_size,
            last_write_time: (u64::from(info.ftLastWriteTime.dwHighDateTime) << 32)
                | u64::from(info.ftLastWriteTime.dwLowDateTime),
        }
    }

    fn wide_path(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }
}

#[cfg(windows)]
pub(crate) use platform::NativeFile;

#[cfg(windows)]
pub(crate) use platform::{fingerprint, flush_file, move_new_file, replace_file};

#[cfg(not(windows))]
mod platform {
    use crate::buffer::mmap_paged::FileFingerprint;
    use std::io;
    use std::path::Path;

    pub(crate) fn fingerprint(path: &Path) -> io::Result<FileFingerprint> {
        let metadata = std::fs::metadata(path)?;
        let last_write_time = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_nanos() as u64);
        Ok(FileFingerprint {
            volume_serial: 0,
            file_index: 0,
            file_size: metadata.len(),
            last_write_time,
        })
    }
    pub(crate) fn flush_file(file: &std::fs::File) -> io::Result<()> {
        file.sync_all()
    }
    pub(crate) fn replace_file(target: &Path, replacement: &Path) -> io::Result<()> {
        std::fs::rename(replacement, target)
    }
    pub(crate) fn move_new_file(target: &Path, replacement: &Path) -> io::Result<()> {
        std::fs::rename(replacement, target)
    }
}

#[cfg(not(windows))]
pub(crate) use platform::{fingerprint, flush_file, move_new_file, replace_file};
