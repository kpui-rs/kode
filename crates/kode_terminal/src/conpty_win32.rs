// @author kongweiguang

#![allow(
    unsafe_code,
    reason = "Win32 ConPTY, HANDLE, and Job Object ownership is isolated in this module."
)]

//! Narrow Win32 ConPTY boundary with blocking background I/O threads and Job Object cleanup.

#[cfg(any(windows, test))]
mod reader;
mod transport;
#[cfg(windows)]
mod win_types;

use std::io;

/// Error type returned by the native pseudo-console wrapper.
pub type ConPtyError = io::Error;

#[cfg(windows)]
mod windows_impl {
    use super::io;
    use super::reader::{
        OutgoingQueue, OutputBuffer, WakeCallback, close_in_background, spawn_exit_watcher,
        spawn_reader_thread, spawn_writer_thread,
    };
    use super::win_types::{
        CLOSE_REAP_WAIT_MS, JOB_OBJECT_BASIC_PROCESS_ID_LIST_CLASS,
        JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JobExtendedLimitInfo, JobProcessIdList, PROCESS_TERMINATE, ProcessEntry32W,
        TH32CS_SNAPPROCESS, descendant_pids,
    };
    use core::mem::size_of;
    use core::ptr::{null, null_mut};
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_MORE_DATA, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Console::{
        COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
        EXTENDED_STARTUPINFO_PRESENT, INFINITE, InitializeProcThreadAttributeList,
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
        STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };
    use windows_sys::core::BOOL;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ReadFile(f: HANDLE, b: *mut u8, n: u32, r: *mut u32, ov: *mut c_void) -> BOOL;
        fn WriteFile(f: HANDLE, b: *const u8, n: u32, w: *mut u32, ov: *mut c_void) -> BOOL;
        fn ResumeThread(thread: HANDLE) -> u32;
        fn GetExitCodeProcess(process: HANDLE, exit_code: *mut u32) -> BOOL;
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> HANDLE;
        fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> BOOL;
        fn SetInformationJobObject(job: HANDLE, cls: u32, info: *const c_void, len: u32) -> BOOL;
        fn QueryInformationJobObject(
            job: HANDLE,
            cls: u32,
            info: *mut c_void,
            len: u32,
            ret: *mut u32,
        ) -> BOOL;
        fn TerminateJobObject(job: HANDLE, exit_code: u32) -> BOOL;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> HANDLE;
        fn Process32FirstW(snapshot: HANDLE, entry: *mut ProcessEntry32W) -> BOOL;
        fn Process32NextW(snapshot: HANDLE, entry: *mut ProcessEntry32W) -> BOOL;
        fn OpenProcess(access: u32, inherit: BOOL, pid: u32) -> HANDLE;
    }

    #[derive(Debug)]
    struct OwnedHandle(HANDLE);
    // SAFETY: Pipe, process, and job kernel handles are valid to share and close once via Arc.
    unsafe impl Send for OwnedHandle {}
    // SAFETY: Pipe, process, and job kernel handles support concurrent Win32 queries and I/O.
    unsafe impl Sync for OwnedHandle {}
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                // SAFETY: This guard owns the handle and closes it exactly once on final drop.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    #[derive(Debug)]
    struct OwnedPseudoConsole(HPCON);
    // SAFETY: HPCON is only accessed under a Mutex or moved once to the close thread.
    unsafe impl Send for OwnedPseudoConsole {}
    impl Drop for OwnedPseudoConsole {
        fn drop(&mut self) {
            // SAFETY: OwnedPseudoConsole exclusively owns this HPCON and closes it once.
            unsafe { ClosePseudoConsole(self.0) };
        }
    }

    struct AttributeList(*mut c_void);
    impl Drop for AttributeList {
        fn drop(&mut self) {
            // SAFETY: pointer refers to storage initialized by InitializeProcThreadAttributeList.
            unsafe { DeleteProcThreadAttributeList(self.0.cast()) };
        }
    }

    struct ForegroundProbe {
        closed: AtomicBool,
        job: Mutex<Option<OwnedHandle>>,
        shell_pid: u32,
    }

    impl ForegroundProbe {
        fn has_foreground_child(&self) -> bool {
            if self.closed.load(Ordering::Acquire) {
                return false;
            }
            let in_job = {
                let guard = self.job.lock().unwrap_or_else(PoisonError::into_inner);
                guard
                    .as_ref()
                    .is_some_and(|job| query_job_has_other_process(job.0, self.shell_pid))
            };
            // MSIX Store pwsh.exe can broker child creation outside the caller's nested job;
            // fall back to a single on-demand snapshot check (zero background polling).
            in_job || has_direct_child_process(self.shell_pid)
        }
    }

    /// Native pseudo-console backed by dedicated blocking reader, writer, and exit threads.
    pub struct ConPty {
        console: Mutex<Option<OwnedPseudoConsole>>,
        output: Arc<OutputBuffer>,
        outgoing: Arc<OutgoingQueue>,
        input_write: Option<Arc<OwnedHandle>>,
        output_read: Option<Arc<OwnedHandle>>,
        process: Option<Arc<OwnedHandle>>,
        probe: Arc<ForegroundProbe>,
        stopped: bool,
    }

    impl core::fmt::Debug for ConPty {
        fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            formatter
                .debug_struct("ConPty")
                .field("stopped", &self.stopped)
                .field("shell_pid", &self.probe.shell_pid)
                .finish_non_exhaustive()
        }
    }

    impl ConPty {
        /// Creates a child process attached to a new Windows pseudo-console.
        pub fn spawn(command: &str, cols: u16, rows: u16) -> io::Result<Self> {
            Self::spawn_in(command, cols, rows, None)
        }
        /// Creates a child process attached to a new Windows pseudo-console in `working_dir`.
        pub fn spawn_in(command: &str, cols: u16, rows: u16, working_dir: Option<&Path>) -> io::Result<Self> {
            Self::spawn_in_with_env(command, cols, rows, working_dir, &[])
        }
        /// Creates a child process in `working_dir` with optional UTF-16 environment overrides.
        pub fn spawn_in_with_env(command: &str, cols: u16, rows: u16, working_dir: Option<&Path>, env: &[(String, String)]) -> io::Result<Self> {
            let resolved_dir = crate::resolve_working_dir(working_dir);
            let (input_read, input_write) = create_pipe()?;
            let (output_read, output_write) = create_pipe()?;
            let console = create_console(bounded_coord(cols, rows), input_read.0, output_write.0)?;
            // Close child-side pipe ends immediately so EOF propagates when ConPTY exits.
            drop((input_read, output_write));
            let (process, thread, shell_pid) =
                match spawn_child_suspended(command, resolved_dir.as_deref(), env, console.0) {
                    Ok(parts) => parts,
                    Err(error) => {
                        close_in_background(move || drop(console));
                        return Err(error);
                    }
                };
            let job = create_job_and_assign(process.0);
            // SAFETY: thread is the valid suspended main thread returned by CreateProcessW.
            unsafe { ResumeThread(thread.0) };
            drop(thread);
            let (input_write, output_read, process) = (Arc::new(input_write), Arc::new(output_read), Arc::new(process));
            let (output, outgoing) = (Arc::new(OutputBuffer::new()), Arc::new(OutgoingQueue::new()));
            let reader_pipe = Arc::clone(&output_read);
            spawn_reader_thread(move |buf| read_pipe_blocking(reader_pipe.0, buf), Arc::clone(&output));
            let writer_pipe = Arc::clone(&input_write);
            spawn_writer_thread(move |buf| write_pipe_blocking(writer_pipe.0, buf), Arc::clone(&outgoing), Arc::clone(&output));
            let exit_process = Arc::clone(&process);
            spawn_exit_watcher(move || wait_process_exit(exit_process.0), Arc::clone(&output));
            Ok(Self {
                console: Mutex::new(Some(console)),
                output,
                outgoing,
                input_write: Some(input_write),
                output_read: Some(output_read),
                process: Some(process),
                probe: Arc::new(ForegroundProbe { closed: AtomicBool::new(false), job: Mutex::new(job), shell_pid }),
                stopped: false,
            })
        }
        /// Drains bytes already read by the background reader without blocking or polling.
        pub fn try_read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.output.drain_into(buffer)
        }
        /// Enqueues up to 64 KiB for the blocking background writer thread.
        pub fn write_bytes(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.outgoing.enqueue(bytes)
        }
        /// Resizes the pseudo-console to a positive bounded grid.
        pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
            let guard = self.console.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(console) = guard.as_ref() else {
                return Ok(());
            };
            // SAFETY: Holding the console mutex prevents shutdown from closing this HPCON mid-call.
            let result = unsafe { ResizePseudoConsole(console.0, bounded_coord(cols, rows)) };
            if result < 0 { Err(io::Error::from_raw_os_error(result)) } else { Ok(()) }
        }
        /// Registers a wake callback invoked by the blocking reader, writer, and exit threads.
        pub fn register_wake(&mut self, wake: WakeCallback) -> bool {
            self.output.register_wake(wake);
            true
        }
        /// Reports whether unread bytes remain in the background output queue.
        pub fn has_pending_output(&self) -> bool {
            self.output.has_pending()
        }
        /// Reports whether the pipe hit EOF or the child exited with no unread output left.
        pub fn is_eof(&self) -> bool {
            (self.output.is_eof() || self.output.child_exited()) && !self.output.has_pending()
        }
        /// Checks on demand whether any child process besides the shell is currently running.
        pub fn has_foreground_child(&self) -> bool {
            self.probe.has_foreground_child()
        }
        /// Returns a thread-safe on-demand probe for UI close confirmation without worker wakes.
        pub fn foreground_child_probe(&self) -> Option<Arc<dyn Fn() -> bool + Send + Sync>> {
            let probe = Arc::clone(&self.probe);
            Some(Arc::new(move || probe.has_foreground_child()))
        }
        /// Returns the shell PID and transitive descendants for test-time reap verification.
        #[cfg(test)]
        pub(crate) fn process_tree_pids(&self) -> Vec<u32> {
            let mut pids = collect_descendant_pids(self.probe.shell_pid);
            pids.push(self.probe.shell_pid);
            pids
        }
        /// Terminates the job tree and escaped descendants, closing ConPTY off the caller thread.
        pub fn shutdown(&mut self) -> io::Result<()> {
            if self.stopped {
                return Ok(());
            }
            self.stopped = true;
            self.probe.closed.store(true, Ordering::Release);
            self.output.abandon();
            self.outgoing.close();
            let console = self.console.lock().unwrap_or_else(PoisonError::into_inner).take();
            let job = self.probe.job.lock().unwrap_or_else(PoisonError::into_inner).take();
            let (process, input_write, output_read) =
                (self.process.take(), self.input_write.take(), self.output_read.take());
            // Capture any MSIX-escaped descendants before killing the shell so none survive.
            let escaped = collect_descendant_pids(self.probe.shell_pid);
            if let Some(ref job_handle) = job {
                // SAFETY: The job handle is owned and terminating it reaps all in-job children.
                unsafe { TerminateJobObject(job_handle.0, 1) };
            } else if let Some(ref proc_handle) = process {
                // SAFETY: Fallback when job assignment was refused by a restrictive parent job.
                unsafe { TerminateProcess(proc_handle.0, 1) };
            }
            for pid in escaped {
                terminate_pid(pid);
            }
            close_in_background(move || {
                drop((console, input_write, output_read));
                if let Some(proc_handle) = process {
                    // SAFETY: Owned process handle; bounded wait reaps the terminated shell.
                    unsafe { WaitForSingleObject(proc_handle.0, CLOSE_REAP_WAIT_MS) };
                }
                drop(job);
            });
            Ok(())
        }
    }

    impl Drop for ConPty {
        fn drop(&mut self) {
            let _ = self.shutdown();
        }
    }

    fn bounded_coord(cols: u16, rows: u16) -> COORD {
        COORD { X: cols.clamp(1, i16::MAX as u16) as i16, Y: rows.clamp(1, i16::MAX as u16) as i16 }
    }

    fn create_console(size: COORD, input: HANDLE, output: HANDLE) -> io::Result<OwnedPseudoConsole> {
        let mut handle = 0_isize;
        // SAFETY: Both pipe handles are live, COORD is bounded, and handle is writable.
        let result = unsafe { CreatePseudoConsole(size, input, output, 0, &mut handle) };
        if result < 0 { Err(io::Error::from_raw_os_error(result)) } else { Ok(OwnedPseudoConsole(handle)) }
    }

    /// Builds a sorted double-NUL-terminated UTF-16 env block merging `overrides` over host env.
    fn build_environment_block(overrides: &[(String, String)]) -> Option<Vec<u16>> {
        if overrides.is_empty() {
            return None;
        }
        let mut merged: std::collections::BTreeMap<String, (String, String)> = std::collections::BTreeMap::new();
        for (k, v) in std::env::vars() {
            if !k.is_empty() && !k.contains('\0') && !k.contains('=') && !v.contains('\0') {
                merged.insert(k.to_ascii_lowercase(), (k, v));
            }
        }
        for (k, v) in overrides {
            if !k.is_empty() && !k.contains('\0') && !k.contains('=') && !v.contains('\0') {
                merged.insert(k.to_ascii_lowercase(), (k.clone(), v.clone()));
            }
        }
        let mut block = Vec::new();
        for (k, v) in merged.into_values() {
            block.extend(k.encode_utf16());
            block.push(u16::from(b'='));
            block.extend(v.encode_utf16());
            block.push(0);
        }
        block.push(0);
        Some(block)
    }

    fn spawn_child_suspended(command: &str, working_dir: Option<&Path>, env: &[(String, String)], console: HPCON) -> io::Result<(OwnedHandle, OwnedHandle, u32)> {
        let mut attribute_bytes = 0_usize;
        // SAFETY: Null attribute list queries the required allocation size for one attribute.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut attribute_bytes) };
        if attribute_bytes == 0 {
            return Err(last_error());
        }
        let mut storage = vec![0_usize; attribute_bytes.div_ceil(size_of::<usize>())];
        let attr_ptr = storage.as_mut_ptr().cast::<c_void>();
        // SAFETY: storage is aligned and sized for at least attribute_bytes.
        if unsafe { InitializeProcThreadAttributeList(attr_ptr.cast(), 1, 0, &mut attribute_bytes) } == 0 {
            return Err(last_error());
        }
        let _attributes = AttributeList(attr_ptr);
        // SAFETY: attr_ptr is initialized and console remains live across CreateProcessW.
        if unsafe { UpdateProcThreadAttribute(attr_ptr.cast(), 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, console as *const HPCON as *const c_void, size_of::<HPCON>(), null_mut(), null_mut()) } == 0 {
            return Err(last_error());
        }
        let mut cmd_line: Vec<u16> = command.encode_utf16().chain(core::iter::once(0)).collect();
        let cwd: Option<Vec<u16>> = working_dir.map(|d| d.as_os_str().encode_wide().chain(core::iter::once(0)).collect());
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
        startup.lpAttributeList = attr_ptr.cast();
        let env_block = build_environment_block(env);
        let env_ptr = env_block.as_ref().map_or(null(), |b| b.as_ptr().cast::<c_void>());
        let mut info = PROCESS_INFORMATION::default();
        let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED;
        // SAFETY: cmd_line is mutable NUL-terminated UTF-16; CREATE_SUSPENDED lets job assignment run first.
        if unsafe { CreateProcessW(null(), cmd_line.as_mut_ptr(), null(), null(), 0, flags, env_ptr, cwd.as_ref().map_or(null(), Vec::as_ptr), &startup.StartupInfo, &mut info) } == 0 {
            return Err(last_error());
        }
        Ok((OwnedHandle(info.hProcess), OwnedHandle(info.hThread), info.dwProcessId))
    }

    fn create_job_and_assign(process: HANDLE) -> Option<OwnedHandle> {
        // SAFETY: Null security attributes and name create an anonymous job object.
        let raw_job = unsafe { CreateJobObjectW(null(), null()) };
        if raw_job.is_null() {
            return None;
        }
        let job = OwnedHandle(raw_job);
        let mut limits = JobExtendedLimitInfo::default();
        // Omit BREAKAWAY_OK so shells cannot detach foreground children from job cleanup.
        limits.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: job is valid and limits points to an initialized JobExtendedLimitInfo.
        let ok = unsafe { SetInformationJobObject(job.0, JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS, (&raw const limits).cast(), size_of::<JobExtendedLimitInfo>() as u32) };
        if ok == 0 {
            return None;
        }
        // SAFETY: job and process are live handles; process is still suspended.
        (unsafe { AssignProcessToJobObject(job.0, process) } != 0).then_some(job)
    }

    fn query_job_has_other_process(job: HANDLE, shell_pid: u32) -> bool {
        let (mut list, mut returned) = (JobProcessIdList::default(), 0_u32);
        // SAFETY: job is owned under mutex and list points to writable initialized storage.
        let ok = unsafe { QueryInformationJobObject(job, JOB_OBJECT_BASIC_PROCESS_ID_LIST_CLASS, (&raw mut list).cast(), size_of::<JobProcessIdList>() as u32, &mut returned) };
        if ok == 0 {
            return last_error().raw_os_error() == Some(ERROR_MORE_DATA as i32);
        }
        if list.number_of_assigned_processes > list.number_of_process_ids_in_list {
            return true;
        }
        let count = (list.number_of_process_ids_in_list as usize).min(list.process_id_list.len());
        let shell = usize::try_from(shell_pid).unwrap_or(0);
        list.process_id_list[..count].iter().any(|&pid| pid != 0 && pid != shell)
    }

    fn snapshot_process_pairs() -> Vec<(u32, u32)> {
        // SAFETY: TH32CS_SNAPPROCESS returns a new owned snapshot handle or INVALID_HANDLE_VALUE.
        let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let snapshot = OwnedHandle(raw);
        let mut entry = ProcessEntry32W::default();
        let mut pairs = Vec::new();
        // SAFETY: snapshot is live and entry.dw_size is initialized to size_of::<ProcessEntry32W>().
        if unsafe { Process32FirstW(snapshot.0, &mut entry) } != 0 {
            loop {
                pairs.push((entry.th32_process_id, entry.th32_parent_process_id));
                // SAFETY: snapshot remains live and entry is writable initialized storage.
                if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
                    break;
                }
            }
        }
        pairs
    }

    fn has_direct_child_process(shell_pid: u32) -> bool {
        snapshot_process_pairs().iter().any(|&(pid, ppid)| ppid == shell_pid && pid != 0 && pid != shell_pid)
    }

    fn collect_descendant_pids(shell_pid: u32) -> Vec<u32> {
        descendant_pids(&snapshot_process_pairs(), shell_pid)
    }

    fn terminate_pid(pid: u32) {
        // SAFETY: Opens a temporary terminate-only handle to a verified descendant PID.
        let raw = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            return;
        }
        let proc_handle = OwnedHandle(raw);
        // SAFETY: proc_handle is a valid PROCESS_TERMINATE handle owned by this scope.
        unsafe { TerminateProcess(proc_handle.0, 1) };
    }

    fn map_pipe_result(ok: BOOL, transferred: u32) -> io::Result<usize> {
        if ok == 0 {
            let error = last_error();
            return if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) { Ok(0) } else { Err(error) };
        }
        Ok(transferred as usize)
    }

    fn read_pipe_blocking(handle: HANDLE, buffer: &mut [u8]) -> io::Result<usize> {
        let (mut read, max_len) = (0_u32, u32::try_from(buffer.len()).unwrap_or(u32::MAX));
        // SAFETY: handle is kept alive by Arc<OwnedHandle> and buffer is writable for max_len.
        map_pipe_result(unsafe { ReadFile(handle, buffer.as_mut_ptr(), max_len, &mut read, null_mut()) }, read)
    }

    fn write_pipe_blocking(handle: HANDLE, bytes: &[u8]) -> io::Result<usize> {
        let (mut written, max_len) = (0_u32, u32::try_from(bytes.len()).unwrap_or(u32::MAX));
        // SAFETY: handle is kept alive by Arc<OwnedHandle> and bytes is readable for max_len.
        map_pipe_result(unsafe { WriteFile(handle, bytes.as_ptr(), max_len, &mut written, null_mut()) }, written)
    }

    fn wait_process_exit(handle: HANDLE) -> Option<u32> {
        // SAFETY: handle is kept alive by Arc<OwnedHandle> for the duration of this blocking wait.
        if unsafe { WaitForSingleObject(handle, INFINITE) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0_u32;
        // SAFETY: Process has signaled exit; code points to a local u32.
        (unsafe { GetExitCodeProcess(handle, &mut code) } != 0).then_some(code)
    }

    fn create_pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
        let (mut read, mut write) = (null_mut(), null_mut());
        // SAFETY: Null attributes create non-inheritable anonymous pipe handles.
        if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
            return Err(last_error());
        }
        Ok((OwnedHandle(read), OwnedHandle(write)))
    }

    fn last_error() -> io::Error {
        // SAFETY: GetLastError reads the calling thread's error state without pointer arguments.
        io::Error::from_raw_os_error(unsafe { GetLastError() } as i32)
    }
}

#[cfg(windows)]
pub use windows_impl::ConPty;
#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use stub::ConPty;
