// @author kongweiguang

#![allow(
    unsafe_code,
    reason = "Win32 ConPTY and HANDLE ownership is isolated in this module."
)]

//! Narrow Win32 ConPTY boundary with owned handles and nonblocking output polling.

use std::io;

/// Error type returned by the native pseudo-console wrapper.
pub type ConPtyError = io::Error;

#[cfg(windows)]
mod windows_impl {
    use super::io;
    use core::mem::size_of;
    use core::ptr::{null, null_mut};
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_NO_DATA, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Console::{
        COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
    };
    use windows_sys::Win32::System::Pipes::{
        CreatePipe, PIPE_NOWAIT, PeekNamedPipe, SetNamedPipeHandleState,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
        EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
        STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };
    use windows_sys::core::BOOL;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ReadFile(
            file: HANDLE,
            buffer: *mut u8,
            bytes_to_read: u32,
            bytes_read: *mut u32,
            overlapped: *mut c_void,
        ) -> BOOL;
        fn WriteFile(
            file: HANDLE,
            buffer: *const u8,
            bytes_to_write: u32,
            bytes_written: *mut u32,
            overlapped: *mut c_void,
        ) -> BOOL;
    }

    const MAX_WRITE_BYTES: usize = 64 * 1024;
    const PROCESS_WAIT_MS: u32 = 400;

    #[derive(Debug)]
    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: This guard owns the handle and closes it exactly once.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    #[derive(Debug)]
    struct OwnedPseudoConsole(Option<HPCON>);

    impl Drop for OwnedPseudoConsole {
        fn drop(&mut self) {
            self.close();
        }
    }

    impl OwnedPseudoConsole {
        fn close(&mut self) {
            if let Some(handle) = self.0.take() {
                // SAFETY: This guard owns the HPCON and takes it before closing to prevent a second close.
                unsafe { ClosePseudoConsole(handle) };
            }
        }
    }

    struct AttributeList {
        pointer: *mut c_void,
    }

    impl Drop for AttributeList {
        fn drop(&mut self) {
            // SAFETY: The pointer refers to initialized storage returned by InitializeProcThreadAttributeList.
            unsafe { DeleteProcThreadAttributeList(self.pointer.cast()) };
        }
    }

    impl core::fmt::Debug for AttributeList {
        fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            formatter
                .debug_struct("AttributeList")
                .finish_non_exhaustive()
        }
    }

    // SAFETY: ConPty exclusively owns its Win32 handles and is transferred to one worker thread.
    unsafe impl Send for ConPty {}

    /// Native pseudo-console and child-process handles, owned by one worker thread.
    #[derive(Debug)]
    pub struct ConPty {
        console: OwnedPseudoConsole,
        input_write: Option<OwnedHandle>,
        output_read: Option<OwnedHandle>,
        process: Option<OwnedHandle>,
        process_thread: Option<OwnedHandle>,
        stopped: bool,
    }

    impl ConPty {
        /// Creates a child process attached to a new Windows pseudo-console.
        pub fn spawn(command: &str, cols: u16, rows: u16) -> io::Result<Self> {
            let (input_read, input_write) = create_pipe()?;
            let (output_read, output_write) = create_pipe()?;
            let size = COORD {
                X: cols.clamp(1, i16::MAX as u16) as i16,
                Y: rows.clamp(1, i16::MAX as u16) as i16,
            };
            let console = create_console(size, input_read.0, output_write.0)?;
            drop(input_read);
            drop(output_write);
            set_nonblocking(&input_write)?;
            let (process, process_thread) = Self::spawn_child(command, &console)?;
            Ok(Self {
                console,
                input_write: Some(input_write),
                output_read: Some(output_read),
                process: Some(process),
                process_thread: Some(process_thread),
                stopped: false,
            })
        }

        fn spawn_child(
            command: &str,
            console: &OwnedPseudoConsole,
        ) -> io::Result<(OwnedHandle, OwnedHandle)> {
            let mut attribute_bytes = 0_usize;
            // SAFETY: A null list with one requested attribute is the documented sizing query.
            unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut attribute_bytes) };
            if attribute_bytes == 0 {
                return Err(last_error());
            }
            let words = attribute_bytes.div_ceil(size_of::<usize>());
            let mut storage = vec![0_usize; words];
            let attribute_pointer = storage.as_mut_ptr().cast::<c_void>();
            // SAFETY: The aligned backing allocation has at least the requested byte size.
            if unsafe {
                InitializeProcThreadAttributeList(
                    attribute_pointer.cast(),
                    1,
                    0,
                    &mut attribute_bytes,
                )
            } == 0
            {
                return Err(last_error());
            }
            let _attributes = AttributeList {
                pointer: attribute_pointer,
            };
            // SAFETY: The attribute list is initialized and the HPCON value remains live through process creation.
            if unsafe {
                UpdateProcThreadAttribute(
                    attribute_pointer.cast(),
                    0,
                    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                    console.0.unwrap_or(0) as *const HPCON as *const c_void,
                    size_of::<HPCON>(),
                    null_mut(),
                    null_mut(),
                )
            } == 0
            {
                return Err(last_error());
            }
            create_child_process(command, attribute_pointer)
        }

        /// Polls for available output and returns immediately when the pipe is empty.
        pub fn try_read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let Some(pipe) = self.output_read.as_ref() else {
                return Ok(0);
            };
            let mut available = 0_u32;
            // SAFETY: The owned pipe is valid and only the byte-count output pointer is supplied.
            if unsafe {
                PeekNamedPipe(
                    pipe.0,
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                )
            } == 0
            {
                let error = last_error();
                if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                    return Ok(0);
                }
                return Err(error);
            }
            let requested = available.min(u32::try_from(buffer.len()).unwrap_or(u32::MAX));
            if requested == 0 {
                return Ok(0);
            }
            let mut read = 0_u32;
            // SAFETY: The output buffer is writable for requested bytes and the pipe has that data available.
            if unsafe {
                ReadFile(
                    pipe.0,
                    buffer.as_mut_ptr().cast(),
                    requested,
                    &mut read,
                    null_mut(),
                )
            } == 0
            {
                let error = last_error();
                if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                    return Ok(0);
                }
                return Err(error);
            }
            Ok(read as usize)
        }

        /// Writes at most 64 KiB to the child input pipe from the worker thread.
        pub fn write_bytes(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let Some(pipe) = self.input_write.as_ref() else {
                return Ok(0);
            };
            let length = bytes.len().min(MAX_WRITE_BYTES);
            let mut written = 0_u32;
            // SAFETY: The source slice is readable for length bytes and the owned pipe is live.
            if unsafe {
                WriteFile(
                    pipe.0,
                    bytes.as_ptr().cast(),
                    length as u32,
                    &mut written,
                    null_mut(),
                )
            } == 0
            {
                let error = last_error();
                if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                    return Ok(0);
                }
                if error.raw_os_error() == Some(ERROR_NO_DATA as i32) {
                    return Err(io::Error::from(io::ErrorKind::WouldBlock));
                }
                return Err(error);
            }
            Ok(written as usize)
        }

        /// Resizes the pseudo-console to a positive bounded grid.
        pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
            let Some(handle) = self.console.0 else {
                return Ok(());
            };
            let size = COORD {
                X: cols.clamp(1, i16::MAX as u16) as i16,
                Y: rows.clamp(1, i16::MAX as u16) as i16,
            };
            // SAFETY: The owned HPCON remains live until shutdown and size dimensions are positive.
            let result = unsafe { ResizePseudoConsole(handle, size) };
            if result < 0 {
                Err(io::Error::from_raw_os_error(result))
            } else {
                Ok(())
            }
        }

        /// Closes pipes and pseudo-console, then waits briefly or terminates and reaps the child.
        pub fn shutdown(&mut self) -> io::Result<()> {
            if self.stopped {
                return Ok(());
            }
            self.stopped = true;
            self.console.close();
            self.input_write.take();
            self.output_read.take();
            if let Some(process) = self.process.as_ref() {
                // SAFETY: The process handle is owned and the timeout is bounded.
                let wait = unsafe { WaitForSingleObject(process.0, PROCESS_WAIT_MS) };
                if wait == WAIT_TIMEOUT {
                    // SAFETY: The process handle is owned and still represents the child process.
                    if unsafe { TerminateProcess(process.0, 1) } == 0 {
                        return Err(last_error());
                    }
                    // SAFETY: The process is terminated and the follow-up wait remains bounded.
                    let reaped = unsafe { WaitForSingleObject(process.0, PROCESS_WAIT_MS) };
                    if reaped != WAIT_OBJECT_0 {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "ConPTY child did not exit after termination",
                        ));
                    }
                } else if wait != WAIT_OBJECT_0 {
                    return Err(last_error());
                }
            }
            self.process.take();
            self.process_thread.take();
            Ok(())
        }
    }

    impl Drop for ConPty {
        fn drop(&mut self) {
            let _ = self.shutdown();
        }
    }

    fn create_console(
        size: COORD,
        input: HANDLE,
        output: HANDLE,
    ) -> io::Result<OwnedPseudoConsole> {
        let mut handle = 0_isize;
        // SAFETY: Both pipe handles are live, the COORD is bounded, and the output pointer is writable.
        let result = unsafe { CreatePseudoConsole(size, input, output, 0, &mut handle) };
        if result < 0 {
            Err(io::Error::from_raw_os_error(result))
        } else {
            Ok(OwnedPseudoConsole(Some(handle)))
        }
    }

    fn set_nonblocking(input: &OwnedHandle) -> io::Result<()> {
        let mode = PIPE_NOWAIT;
        // SAFETY: The owned input pipe is live and mode points to a valid DWORD for this call.
        if unsafe { SetNamedPipeHandleState(input.0, &mode, null(), null()) } == 0 {
            Err(last_error())
        } else {
            Ok(())
        }
    }

    fn create_child_process(
        command: &str,
        attributes: *mut c_void,
    ) -> io::Result<(OwnedHandle, OwnedHandle)> {
        let mut command_line: Vec<u16> =
            command.encode_utf16().chain(core::iter::once(0)).collect();
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        startup.lpAttributeList = attributes.cast();
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: The command buffer is writable and NUL-terminated; startup and output structures are initialized.
        if unsafe {
            CreateProcessW(
                null(),
                command_line.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                null(),
                null(),
                &startup.StartupInfo,
                &mut info,
            )
        } == 0
        {
            return Err(last_error());
        }
        Ok((OwnedHandle(info.hProcess), OwnedHandle(info.hThread)))
    }

    fn create_pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
        let mut read = null_mut();
        let mut write = null_mut();
        // SAFETY: Both output pointers are writable and null attributes create non-inheritable pipe handles.
        if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
            return Err(last_error());
        }
        Ok((OwnedHandle(read), OwnedHandle(write)))
    }

    fn last_error() -> io::Error {
        // SAFETY: GetLastError reads the calling thread's Win32 error state and has no pointer arguments.
        io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
    }
}

#[cfg(windows)]
pub use windows_impl::ConPty;

#[cfg(not(windows))]
#[derive(Debug)]
pub struct ConPty;

#[cfg(not(windows))]
impl ConPty {
    /// Reports that native ConPTY is only available on Windows.
    pub fn spawn(_command: &str, _cols: u16, _rows: u16) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ConPTY is only available on Windows",
        ))
    }

    /// Returns no output on unsupported hosts.
    pub fn try_read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }

    /// Reports that native input is unsupported on this host.
    pub fn write_bytes(&mut self, _bytes: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ConPTY is only available on Windows",
        ))
    }

    /// Reports that native resize is unsupported on this host.
    pub fn resize(&mut self, _cols: u16, _rows: u16) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ConPTY is only available on Windows",
        ))
    }

    /// Completes an empty shutdown on unsupported hosts.
    pub fn shutdown(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl crate::PtyTransport for ConPty {
    /// Adapts the compatibility read method to the worker transport contract.
    fn read_output(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.try_read(buffer)
    }

    /// Adapts the compatibility write method to the worker transport contract.
    fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.write_bytes(bytes)
    }

    /// Resizes the existing ConPTY handle.
    fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        Self::resize(self, cols, rows)
    }

    /// Shuts down the existing ConPTY handle and child process.
    fn shutdown(&mut self) -> io::Result<()> {
        Self::shutdown(self)
    }
}
