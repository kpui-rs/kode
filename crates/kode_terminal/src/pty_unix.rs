// @author kongweiguang

//! Portable command parsing and the Unix POSIX pseudo-terminal boundary.

mod portable;

pub use portable::{PollOutcome, UnixPtyError, classify_poll, shell_argv, validate_dimensions};

#[cfg(unix)]
#[allow(unsafe_code, reason = "This module is the POSIX PTY FFI boundary")]
mod native {
    use super::{PollOutcome, UnixPtyError, classify_poll, validate_dimensions};
    use crate::PtyTransport;
    use core::ffi::{c_char, c_int, c_short, c_ulong, c_void};
    use std::ffi::CString;
    use std::io;
    use std::os::fd::RawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    #[cfg(target_os = "linux")]
    const TIOCSCTTY: c_ulong = 0x540e;
    #[cfg(target_os = "macos")]
    const TIOCSCTTY: c_ulong = 0x2000_7461;
    #[cfg(target_os = "linux")]
    const TIOCSWINSZ: c_ulong = 0x5414;
    #[cfg(target_os = "macos")]
    const TIOCSWINSZ: c_ulong = 0x8008_7467;
    #[cfg(target_os = "linux")]
    const O_NONBLOCK: c_int = 0x800;
    #[cfg(target_os = "macos")]
    const O_NONBLOCK: c_int = 0x0004;
    #[cfg(target_os = "linux")]
    const EAGAIN: i32 = 11;
    #[cfg(target_os = "macos")]
    const EAGAIN: i32 = 35;
    const EIO: i32 = 5;
    const EINTR: i32 = 4;
    const F_GETFL: c_int = 3;
    const F_SETFL: c_int = 4;
    const POLLIN: c_short = 0x0001;
    const POLLOUT: c_short = 0x0004;
    const POLLERR: c_short = 0x0008;
    const POLLHUP: c_short = 0x0010;
    const POLLNVAL: c_short = 0x0020;
    const WNOHANG: c_int = 1;
    const SIGKILL: c_int = 9;
    const SIGTERM: c_int = 15;

    #[repr(C)]
    struct WinSize {
        rows: u16,
        cols: u16,
        x_pixels: u16,
        y_pixels: u16,
    }

    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: c_short,
        revents: c_short,
    }

    // POSIX C ABI declarations called only with owned descriptors and valid buffers.
    #[cfg_attr(target_os = "linux", link(name = "util"))]
    unsafe extern "C" {
        fn openpty(
            master: *mut c_int,
            slave: *mut c_int,
            name: *mut c_char,
            termios: *const c_void,
            size: *const WinSize,
        ) -> c_int;
        fn fork() -> c_int;
        fn setsid() -> c_int;
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        fn dup2(old_fd: c_int, new_fd: c_int) -> c_int;
        fn chdir(path: *const c_char) -> c_int;
        fn execvp(file: *const c_char, argv: *const *const c_char) -> c_int;
        fn _exit(status: c_int) -> !;
        fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
        fn poll(descriptors: *mut PollFd, count: usize, timeout: c_int) -> c_int;
        fn read(fd: c_int, buffer: *mut c_void, count: usize) -> isize;
        fn write(fd: c_int, buffer: *const c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
        fn kill(pid: c_int, signal: c_int) -> c_int;
        fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    }

    /// Owned POSIX PTY master and its child process.
    #[derive(Debug)]
    pub struct UnixPty {
        master: Option<RawFd>,
        child: Option<c_int>,
    }

    impl UnixPty {
        /// Creates a non-blocking PTY and executes the requested shell command.
        pub fn spawn(command: &str, cols: u16, rows: u16) -> io::Result<Self> {
            Self::spawn_in(command, cols, rows, None)
        }

        /// Creates a non-blocking PTY and executes the requested shell command in an optional working directory.
        pub fn spawn_in(
            command: &str,
            cols: u16,
            rows: u16,
            working_dir: Option<&Path>,
        ) -> io::Result<Self> {
            validate_dimensions(cols, rows).map_err(UnixPtyError::into_io_error)?;
            let argv = super::shell_argv(command, std::env::var("SHELL").ok().as_deref())
                .map_err(UnixPtyError::into_io_error)?;
            let arguments = argv
                .iter()
                .map(|argument| CString::new(argument.as_str()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| UnixPtyError::InvalidCommand.into_io_error())?;
            let cwd = crate::resolve_working_dir(working_dir)
                .and_then(|dir| CString::new(dir.as_os_str().as_bytes()).ok());
            let mut pointers: Vec<*const c_char> =
                arguments.iter().map(|argument| argument.as_ptr()).collect();
            pointers.push(ptr::null());
            let size = WinSize {
                rows,
                cols,
                x_pixels: 0,
                y_pixels: 0,
            };
            let mut master = -1;
            let mut slave = -1;
            // SAFETY: The output pointers reference live integers and optional PTY metadata pointers are null.
            let opened =
                unsafe { openpty(&mut master, &mut slave, ptr::null_mut(), ptr::null(), &size) };
            if opened < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: The PTY descriptors are valid and the child inherits the prepared argv and cwd storage.
            let child = unsafe { fork() };
            if child == 0 {
                // SAFETY: The child owns the inherited slave descriptor and uses valid NUL-terminated argv and cwd pointers.
                unsafe {
                    if setsid() < 0 || ioctl(slave, TIOCSCTTY, 0) < 0 {
                        _exit(126);
                    }
                    if dup2(slave, 0) < 0 || dup2(slave, 1) < 0 || dup2(slave, 2) < 0 {
                        _exit(126);
                    }
                    close(master);
                    if slave > 2 {
                        close(slave);
                    }
                    if let Some(dir) = cwd.as_ref() {
                        // Ignore race if directory disappeared after validation; chdir is async-signal-safe.
                        let _ = chdir(dir.as_ptr());
                    }
                    execvp(arguments[0].as_ptr(), pointers.as_ptr());
                    _exit(127);
                }
            }
            if child < 0 {
                let error = io::Error::last_os_error();
                close_fd(master);
                close_fd(slave);
                return Err(error);
            }
            close_fd(slave);
            if let Err(error) = set_nonblocking(master) {
                signal_child(child, SIGKILL);
                let _ = reap_blocking(child);
                close_fd(master);
                return Err(error);
            }
            Ok(Self {
                master: Some(master),
                child: Some(child),
            })
        }

        /// Closes the PTY and terminates and reaps a child that has not exited.
        pub fn shutdown(&mut self) -> io::Result<()> {
            if let Some(master) = self.master.take() {
                close_fd(master);
            }
            let Some(child) = self.child.take() else {
                return Ok(());
            };
            if reap_nonblocking(child)? {
                return Ok(());
            }
            signal_child(child, SIGTERM);
            if reap_nonblocking(child)? {
                return Ok(());
            }
            signal_child(child, SIGKILL);
            reap_blocking(child)
        }
    }

    impl PtyTransport for UnixPty {
        /// Reads currently available bytes and treats PTY `EIO` as end of output.
        fn read_output(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let Some(master) = self.master else {
                return Ok(0);
            };
            if buffer.is_empty() || poll_fd(master, POLLIN)? != PollOutcome::Ready {
                return Ok(0);
            }
            loop {
                // SAFETY: The master descriptor is owned and the destination is writable for its full length.
                let count = unsafe { read(master, buffer.as_mut_ptr().cast(), buffer.len()) };
                if count >= 0 {
                    return Ok(count as usize);
                }
                let error = io::Error::last_os_error();
                match UnixPtyError::from_os_error(error.raw_os_error(), EAGAIN, EIO) {
                    UnixPtyError::WouldBlock | UnixPtyError::EndOfStream => return Ok(0),
                    _ if error.raw_os_error() == Some(EINTR) => continue,
                    _ => return Err(error),
                }
            }
        }

        /// Writes a bounded non-blocking input prefix to the PTY master.
        fn write_input(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let Some(master) = self.master else {
                return Ok(0);
            };
            if bytes.is_empty() {
                return Ok(0);
            }
            match poll_fd(master, POLLOUT)? {
                PollOutcome::Ready => {}
                PollOutcome::Closed => return Ok(0),
                PollOutcome::Idle => return Err(io::Error::from(io::ErrorKind::WouldBlock)),
                PollOutcome::Failed => return Err(io::Error::last_os_error()),
            }
            loop {
                // SAFETY: The master descriptor is owned and the source is readable for its full length.
                let count = unsafe { write(master, bytes.as_ptr().cast(), bytes.len()) };
                if count >= 0 {
                    return Ok(count as usize);
                }
                let error = io::Error::last_os_error();
                match UnixPtyError::from_os_error(error.raw_os_error(), EAGAIN, EIO) {
                    UnixPtyError::WouldBlock => {
                        return Err(UnixPtyError::WouldBlock.into_io_error());
                    }
                    UnixPtyError::EndOfStream => return Ok(0),
                    _ if error.raw_os_error() == Some(EINTR) => continue,
                    _ => return Err(error),
                }
            }
        }

        /// Applies the requested dimensions to the PTY master.
        fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
            validate_dimensions(cols, rows).map_err(UnixPtyError::into_io_error)?;
            let Some(master) = self.master else {
                return Ok(());
            };
            let size = WinSize {
                rows,
                cols,
                x_pixels: 0,
                y_pixels: 0,
            };
            // SAFETY: The descriptor is owned and the ioctl argument points to a live winsize structure.
            if unsafe { ioctl(master, TIOCSWINSZ, &size) } < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        /// Closes the PTY and reaps its child process.
        fn shutdown(&mut self) -> io::Result<()> {
            Self::shutdown(self)
        }
    }

    impl Drop for UnixPty {
        fn drop(&mut self) {
            let _ = self.shutdown();
        }
    }

    /// Marks one PTY descriptor non-blocking without changing its other status flags.
    fn set_nonblocking(fd: RawFd) -> io::Result<()> {
        // SAFETY: The descriptor is open and F_GETFL takes no third argument.
        let flags = unsafe { fcntl(fd, F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: The descriptor is open and the flags value came from F_GETFL.
        if unsafe { fcntl(fd, F_SETFL, flags | O_NONBLOCK) } < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Polls one descriptor immediately and converts its event mask to a portable result.
    fn poll_fd(fd: RawFd, requested: c_short) -> io::Result<PollOutcome> {
        let mut descriptor = PollFd {
            fd,
            events: requested,
            revents: 0,
        };
        loop {
            // SAFETY: The descriptor array points to one initialized pollfd and timeout zero is non-blocking.
            let result = unsafe { poll(&mut descriptor, 1, 0) };
            if result < 0 && io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            let outcome = classify_poll(
                result,
                descriptor.revents,
                requested,
                POLLHUP | POLLERR,
                POLLNVAL,
            );
            if outcome == PollOutcome::Failed {
                return Err(io::Error::last_os_error());
            }
            return Ok(outcome);
        }
    }

    /// Closes one owned descriptor and ignores an already-closed descriptor.
    fn close_fd(fd: RawFd) {
        // SAFETY: The descriptor was returned by openpty and ownership is consumed by this call.
        let _ = unsafe { close(fd) };
    }

    /// Sends a termination signal and treats an already-exited process as handled.
    fn signal_child(child: c_int, signal: c_int) {
        // SAFETY: The PID came from fork and signaling an exited child only reports an ignorable error.
        let _ = unsafe { kill(child, signal) };
    }

    /// Reaps an exited child without waiting for a running process.
    fn reap_nonblocking(child: c_int) -> io::Result<bool> {
        loop {
            let mut status = 0;
            // SAFETY: The PID came from fork and status points to writable integer storage.
            let result = unsafe { waitpid(child, &mut status, WNOHANG) };
            if result == 0 {
                return Ok(false);
            }
            if result == child {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(EINTR) {
                continue;
            }
            return Err(error);
        }
    }

    /// Waits until a child has been reaped after a forced termination signal.
    fn reap_blocking(child: c_int) -> io::Result<()> {
        loop {
            let mut status = 0;
            // SAFETY: The PID came from fork and status points to writable integer storage.
            let result = unsafe { waitpid(child, &mut status, 0) };
            if result == child {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(EINTR) {
                return Err(error);
            }
        }
    }
}

#[cfg(unix)]
pub use native::UnixPty;
