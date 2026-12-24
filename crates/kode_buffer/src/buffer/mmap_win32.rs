// @author kongweiguang
#![allow(
    unsafe_code,
    reason = "Win32 file handles and overlapped buffers are confined to this adapter"
)]
//! Win32 positional file reads, handle consistency, and save publication calls.
#[cfg(windows)]
mod platform {
    use crate::buffer::index::{MAX_POSITIONAL_READ_BYTES, ProgressiveSparseIndex};
    use crate::buffer::mmap_paged::FileFingerprint;
    use crate::buffer::mmap_win32_helpers::wide_path;
    use crate::buffer::source::{ReadCancellation, SourceConsistencyPolicy};
    use std::fmt;
    use std::io::{self, ErrorKind};
    use std::path::Path;
    use std::sync::{Arc, Mutex, MutexGuard};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateFileW, DELETE, FILE_ATTRIBUTE_NORMAL,
        FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FileDispositionInfo, FlushFileBuffers, GetFileInformationByHandle,
        GetFinalPathNameByHandleW, MOVEFILE_WRITE_THROUGH, MoveFileExW, OPEN_EXISTING,
        REPLACEFILE_IGNORE_MERGE_ERRORS, ReadFile, ReplaceFileW, SetFileInformationByHandle,
        VOLUME_NAME_DOS,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0,
    };
    use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
    /// Owned Win32 handle closed exactly once.
    #[derive(Debug)]
    pub(crate) struct OwnedHandle(pub(crate) isize);
    impl Drop for OwnedHandle {
        /// Closes the handle acquired by the matching Win32 constructor.
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: This guard owns the live handle and closes it once during drop.
                unsafe {
                    CloseHandle(self.0 as HANDLE);
                }
            }
        }
    }
    pub(crate) struct ReadSlotState {
        overlapped: OVERLAPPED,
        buffer: Box<[u8]>,
    }
    // SAFETY: The state is only accessed behind its slot mutex, and the lock stays held until any kernel I/O using its pointers has completed.
    unsafe impl Send for ReadSlotState {}
    impl fmt::Debug for ReadSlotState {
        /// Formats slot metadata without exposing its scratch bytes.
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter
                .debug_struct("ReadSlotState")
                .field("buffer_bytes", &self.buffer.len())
                .finish_non_exhaustive()
        }
    }
    #[derive(Debug)]
    pub(crate) struct ReadSlot {
        event: OwnedHandle,
        pub(crate) state: Mutex<ReadSlotState>,
    }
    impl ReadSlot {
        /// Allocates one manual-reset event and its stable 256 KiB scratch buffer.
        pub(crate) fn new() -> io::Result<Self> {
            // SAFETY: Null attributes and name request a private manual-reset event with no initial signal.
            let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                event: OwnedHandle(event as isize),
                state: Mutex::new(ReadSlotState {
                    overlapped: OVERLAPPED::default(),
                    buffer: vec![0; MAX_POSITIONAL_READ_BYTES].into_boxed_slice(),
                }),
            })
        }
    }

    /// Overlapped file source with two indexing and two interactive read slots.
    #[derive(Debug)]
    pub(crate) struct NativeFile {
        pub(crate) handle: OwnedHandle,
        pub(crate) length: u64,
        pub(crate) fingerprint: FileFingerprint,
        pub(crate) policy: SourceConsistencyPolicy,
        pub(crate) slots: Vec<ReadSlot>,
        pub(crate) index: Option<Arc<ProgressiveSparseIndex>>,
    }

    impl NativeFile {
        /// Opens an explicitly selected read-only consistency policy.
        pub(crate) fn open_with_policy(
            path: &Path,
            policy: SourceConsistencyPolicy,
        ) -> io::Result<Self> {
            let wide = wide_path(path);
            let sharing = match policy {
                SourceConsistencyPolicy::OwnedMemory => {
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
                }
                SourceConsistencyPolicy::StableHandle => FILE_SHARE_READ | FILE_SHARE_DELETE,
                SourceConsistencyPolicy::LiveReadOnly => {
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
                }
            };
            // SAFETY: `wide` is NUL-terminated and optional pointers are null as required by CreateFileW.
            let raw = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ | FILE_READ_ATTRIBUTES,
                    sharing,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let handle = OwnedHandle(raw as isize);
            Self::from_owned_handle(handle, policy)
        }

        /// Returns the file identity and size fingerprint captured from the open handle.
        #[must_use]
        pub(crate) const fn fingerprint(&self) -> FileFingerprint {
            self.fingerprint
        }

        /// Executes one read while holding its dedicated overlapped slot through completion.
        pub(crate) fn read_in_slot(
            &self,
            slot: &ReadSlot,
            mut state: MutexGuard<'_, ReadSlotState>,
            offset: u64,
            destination: &mut [u8],
            cancellation: Option<&ReadCancellation>,
        ) -> io::Result<usize> {
            let amount = destination
                .len()
                .min(MAX_POSITIONAL_READ_BYTES)
                .min((self.length - offset) as usize);
            if amount == 0 {
                return Ok(0);
            }
            // SAFETY: The event is owned by this slot and is not used by another in-flight operation.
            if unsafe { ResetEvent(slot.event.0 as HANDLE) } == 0 {
                return Err(io::Error::last_os_error());
            }
            state.overlapped = OVERLAPPED {
                Anonymous: OVERLAPPED_0 {
                    Anonymous: OVERLAPPED_0_0 {
                        Offset: offset as u32,
                        OffsetHigh: (offset >> 32) as u32,
                    },
                },
                hEvent: slot.event.0 as HANDLE,
                ..OVERLAPPED::default()
            };
            // SAFETY: The slot buffer and OVERLAPPED remain exclusively borrowed until the completion event is drained.
            let started = unsafe {
                ReadFile(
                    self.handle.0 as HANDLE,
                    state.buffer.as_mut_ptr(),
                    amount as u32,
                    std::ptr::null_mut(),
                    &mut state.overlapped,
                )
            };
            if started == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                    return Err(error);
                }
            }
            let mut transferred = 0_u32;
            loop {
                if cancellation.is_some_and(ReadCancellation::is_cancelled) {
                    cancel_and_drain(self.handle.0 as HANDLE, &state.overlapped);
                    return Err(io::Error::new(
                        ErrorKind::Interrupted,
                        "positional read cancelled",
                    ));
                }
                // SAFETY: The event belongs to the active request and the slot remains locked until completion.
                let wait = unsafe { WaitForSingleObject(slot.event.0 as HANDLE, 10) };
                if wait == WAIT_TIMEOUT {
                    continue;
                }
                if wait != WAIT_OBJECT_0 {
                    let error = io::Error::last_os_error();
                    cancel_and_drain(self.handle.0 as HANDLE, &state.overlapped);
                    return Err(error);
                }
                // SAFETY: The event is signaled, so the kernel has finished using both overlapped pointers.
                let completed = unsafe {
                    GetOverlappedResult(
                        self.handle.0 as HANDLE,
                        &state.overlapped,
                        &mut transferred,
                        0,
                    )
                };
                if completed == 0 {
                    return Err(io::Error::last_os_error());
                }
                let count = (transferred as usize).min(amount);
                destination[..count].copy_from_slice(&state.buffer[..count]);
                return Ok(count);
            }
        }
    }

    /// Creates a temporary file whose retained handle supports bound cleanup.
    pub(crate) fn create_temp_file(path: &Path) -> io::Result<std::fs::File> {
        use std::os::windows::io::FromRawHandle;

        let wide = wide_path(path);
        // SAFETY: `wide` is NUL-terminated and all optional CreateFileW pointers are null.
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE | DELETE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let handle = std::mem::ManuallyDrop::new(OwnedHandle(raw as isize));
        // SAFETY: ManuallyDrop prevents a second close while ownership moves once into File.
        Ok(unsafe { std::fs::File::from_raw_handle(handle.0 as _) })
    }

    /// Cancels one request and blocks until Windows reports its final completion.
    fn cancel_and_drain(handle: HANDLE, overlapped: &OVERLAPPED) {
        // SAFETY: The request is identified by its live OVERLAPPED and remains owned by the locked slot.
        unsafe {
            CancelIoEx(handle, overlapped);
        }
        let mut transferred = 0_u32;
        // SAFETY: Waiting here keeps the OVERLAPPED and buffer alive until completion or cancellation is final.
        unsafe {
            GetOverlappedResult(handle, overlapped, &mut transferred, 1);
        }
    }
    /// Opens a WAL handle whose read-only sharing excludes every other writer.
    pub(crate) fn open_wal_exclusive(path: &Path, write_access: bool) -> io::Result<std::fs::File> {
        use std::os::windows::io::FromRawHandle;

        let wide = wide_path(path);
        // SAFETY: `wide` is NUL-terminated and optional pointers are null; the returned handle is live.
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                if write_access {
                    GENERIC_READ | GENERIC_WRITE
                } else {
                    GENERIC_READ
                },
                FILE_SHARE_READ,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let handle = std::mem::ManuallyDrop::new(OwnedHandle(raw as isize));
        // SAFETY: ManuallyDrop prevents a second close while ownership moves once into File.
        Ok(unsafe { std::fs::File::from_raw_handle(handle.0 as _) })
    }
    /// Calls the system-preferred RNG for one chunk of at most `u32::MAX` bytes.
    pub(crate) fn bcrypt_gen_random(output: &mut [u8]) -> i32 {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                algorithm: *mut core::ffi::c_void,
                output: *mut u8,
                length: u32,
                flags: u32,
            ) -> i32;
        }

        // SAFETY: The chunk is writable and a null algorithm is required with flag two.
        unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                output.as_mut_ptr(),
                output.len() as u32,
                2,
            )
        }
    }
    /// Flushes a file while its Rust owner retains the underlying handle.
    pub(crate) fn flush_file(file: &std::fs::File) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: `file` owns this raw handle throughout the synchronous flush call.
        let result = unsafe { FlushFileBuffers(file.as_raw_handle() as HANDLE) };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    /// Replaces an existing target through `ReplaceFileW` with a controlled backup.
    pub(crate) fn replace_file(
        target: &Path,
        replacement: &Path,
        expected_target_identity: Option<FileFingerprint>,
    ) -> io::Result<Option<std::path::PathBuf>> {
        crate::buffer::mmap_paged::verify_target_identity(target, expected_target_identity)?;
        let backup = crate::buffer::mmap_paged::controlled_backup_path(target);
        let target_wide = wide_path(target);
        let replacement_wide = wide_path(replacement);
        let backup_wide = wide_path(&backup);
        // SAFETY: All paths remain live and optional exclude/reserved pointers are null.
        let result = unsafe {
            ReplaceFileW(
                target_wide.as_ptr(),
                replacement_wide.as_ptr(),
                backup_wide.as_ptr(),
                REPLACEFILE_IGNORE_MERGE_ERRORS,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if result == 0 {
            let error = io::Error::last_os_error();
            return if backup.exists() {
                Err(crate::buffer::mmap_paged::recovery_required_error())
            } else {
                Err(error)
            };
        }
        let verified = expected_target_identity
            .map(|expected| {
                crate::buffer::mmap_win32_safe::fingerprint(&backup)
                    .is_ok_and(|actual| actual == expected)
            })
            .unwrap_or(true);
        if !verified {
            return Err(crate::buffer::mmap_paged::recovery_required_error());
        }
        Ok(Some(backup))
    }
    /// Returns the current path named by a retained handle, not a reopened path.
    pub(crate) fn handle_path(file: &std::fs::File) -> io::Result<std::path::PathBuf> {
        use std::os::windows::io::AsRawHandle;

        let mut buffer = vec![0_u16; 32_768];
        // SAFETY: The handle remains open and the UTF-16 buffer is writable for its full length.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle() as HANDLE,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                VOLUME_NAME_DOS,
            )
        };
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        let length = usize::try_from(length)
            .map_err(|_| io::Error::other("handle path exceeds address space"))?;
        if length >= buffer.len() {
            return Err(io::Error::other("handle path exceeds the fixed buffer"));
        }
        Ok(std::path::PathBuf::from(
            String::from_utf16(&buffer[..length])
                .map_err(|_| io::Error::other("handle path is not valid UTF-16"))?,
        ))
    }

    /// Marks the retained handle itself for deletion, never a replacement directory entry.
    pub(crate) fn delete_owned_handle(file: &std::fs::File) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;

        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: The handle is live and `disposition` is a valid read-only input struct.
        let result = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle() as HANDLE,
                FileDispositionInfo,
                &disposition as *const _ as *const core::ffi::c_void,
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Publishes a new file without replacing a target that appeared concurrently.
    pub(crate) fn move_new_file(
        target: &Path,
        replacement: &Path,
        expected_target_identity: Option<FileFingerprint>,
    ) -> io::Result<()> {
        crate::buffer::mmap_paged::verify_target_identity(target, expected_target_identity)?;
        let target = wide_path(target);
        let replacement = wide_path(replacement);
        // SAFETY: Both path buffers are NUL-terminated and remain live through this call.
        let result = unsafe {
            MoveFileExW(
                replacement.as_ptr(),
                target.as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Flushes the parent directory after a namespace publication.
    pub(crate) fn sync_parent_dir(path: &Path) -> io::Result<()> {
        let parent = path
            .parent()
            .filter(|directory| !directory.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let wide = wide_path(parent);
        // SAFETY: `wide` is live and backup semantics permit this directory handle.
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let handle = OwnedHandle(raw as isize);
        // SAFETY: The live directory handle remains owned until after the flush returns.
        if unsafe { FlushFileBuffers(handle.0 as HANDLE) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Queries the identity and file length from an open handle.
    pub(crate) fn query_information(handle: HANDLE) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        // SAFETY: Zero is a valid initialization state for this plain Win32 output structure.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: `info` is writable output memory and `handle` remains open for the call.
        let result = unsafe { GetFileInformationByHandle(handle, &mut info) };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(info)
        }
    }
}

#[cfg(windows)]
pub(crate) use platform::{NativeFile, OwnedHandle, ReadSlot};

#[cfg(windows)]
pub(crate) use super::mmap_win32_safe::fingerprint_open_file;
#[cfg(windows)]
pub(crate) use platform::query_information;

#[cfg(windows)]
pub(crate) use super::mmap_win32_safe::{fingerprint, fingerprint_of_file, has_multiple_hardlinks};

#[cfg(windows)]
pub(crate) use platform::{
    bcrypt_gen_random, create_temp_file, delete_owned_handle, flush_file, handle_path,
    move_new_file, open_wal_exclusive, replace_file, sync_parent_dir,
};

#[cfg(not(windows))]
pub(crate) use crate::buffer::mmap_portable::{
    create_temp_file, fingerprint, fingerprint_of_file, fingerprint_open_file, flush_file,
    has_multiple_hardlinks, move_new_file, open_wal_exclusive, replace_file, sync_parent_dir,
};
