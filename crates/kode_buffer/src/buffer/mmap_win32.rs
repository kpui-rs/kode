// @author kongweiguang
#![allow(
    unsafe_code,
    reason = "Win32 file handles and overlapped buffers are confined to this adapter"
)]

//! Win32 positional file reads, handle consistency, and save publication calls.

#[cfg(windows)]
mod platform {
    use std::fmt;
    use std::io::{self, ErrorKind};
    use std::path::Path;
    use std::sync::{Arc, Mutex, MutexGuard};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FlushFileBuffers, GetFileInformationByHandle, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        OPEN_EXISTING, ReadFile, ReplaceFileW,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0,
    };
    use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};

    use crate::buffer::index::{MAX_POSITIONAL_READ_BYTES, ProgressiveSparseIndex};
    use crate::buffer::mmap_paged::FileFingerprint;
    use crate::buffer::mmap_win32_helpers::{fingerprint_from_info, wide_path};
    use crate::buffer::source::{ReadCancellation, SourceConsistencyPolicy};

    /// Owned Win32 handle closed exactly once.
    #[derive(Debug)]
    struct OwnedHandle(isize);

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
        fn new() -> io::Result<Self> {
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
        handle: OwnedHandle,
        pub(crate) length: u64,
        fingerprint: FileFingerprint,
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
            let info = query_information(handle.0 as HANDLE)?;
            let length = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
            let fingerprint = fingerprint_from_info(&info, length);
            let slots = (0..4)
                .map(|_| ReadSlot::new())
                .collect::<io::Result<Vec<_>>>()?;
            let index = if policy != SourceConsistencyPolicy::OwnedMemory {
                Some(Arc::new(ProgressiveSparseIndex::new(length)?))
            } else {
                None
            };
            Ok(Self {
                handle,
                length,
                fingerprint,
                policy,
                slots,
                index,
            })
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

    /// Replaces an existing target with a flushed sibling file.
    pub(crate) fn replace_file(target: &Path, replacement: &Path) -> io::Result<()> {
        let target = wide_path(target);
        let replacement = wide_path(replacement);
        // SAFETY: Both NUL-terminated path buffers stay alive for the duration of ReplaceFileW.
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

    /// Publishes a new file without replacing a target that appeared concurrently.
    pub(crate) fn move_new_file(target: &Path, replacement: &Path) -> io::Result<()> {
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

    /// Queries the identity and file length from an open handle.
    fn query_information(handle: HANDLE) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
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
pub(crate) use platform::NativeFile;

#[cfg(windows)]
pub(crate) use super::mmap_win32_safe::fingerprint;

#[cfg(windows)]
pub(crate) use platform::{flush_file, move_new_file, replace_file};

#[cfg(windows)]
pub(crate) fn sync_parent_dir(_path: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(windows))]
pub(crate) use crate::buffer::mmap_portable::{
    fingerprint, flush_file, move_new_file, replace_file, sync_parent_dir,
};
