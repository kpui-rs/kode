// @author kongweiguang
#![deny(unsafe_code)]

//! Safe standard-library exclusive locks for active recovery streams.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// An owned exclusive lock file. The file remains in place after unlock so a
/// later opener cannot race with cleanup by deleting a live lock path.
#[derive(Debug)]
pub struct StreamLock {
    file: File,
    path: PathBuf,
}

impl StreamLock {
    /// Opens or creates `path` and acquires its exclusive standard-library lock.
    /// Contention is returned as `ErrorKind::WouldBlock` and never modified further.
    pub fn acquire(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self {
                file,
                path: path.to_path_buf(),
            }),
            Err(TryLockError::WouldBlock) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                format!("recovery stream is locked: {}", path.display()),
            )),
            Err(TryLockError::Error(error)) if is_contention(&error) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                format!("recovery stream is locked: {}", path.display()),
            )),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Returns the locked path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns whether another opener currently cannot acquire this path.
    /// This probe uses a separate handle and does not alter the held lock.
    pub fn is_locked(path: &Path) -> bool {
        match Self::acquire(path) {
            Ok(lock) => {
                drop(lock);
                false
            }
            Err(error) => error.kind() == io::ErrorKind::WouldBlock,
        }
    }

    /// Releases the lock explicitly. Dropping the guard also releases it.
    pub fn release(self) -> io::Result<()> {
        self.file.unlock()
    }
}

impl Drop for StreamLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn is_contention(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::WouldBlock {
        return true;
    }
    // Windows and Unix use different native error numbers for lock contention.
    matches!(error.raw_os_error(), Some(11 | 32 | 33 | 35))
}

#[cfg(test)]
mod tests {
    use super::StreamLock;

    #[test]
    fn second_handle_cannot_lock_the_same_stream() {
        let path = std::env::temp_dir().join(format!(
            "kode-stream-lock-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        let first = StreamLock::acquire(&path);
        let first = first.unwrap_or_else(|error| panic!("{error}"));
        let second = StreamLock::acquire(&path);
        assert_eq!(
            second.err().map(|error| error.kind()),
            Some(std::io::ErrorKind::WouldBlock)
        );
        first.release().unwrap_or_else(|error| panic!("{error}"));
        let third = StreamLock::acquire(&path);
        assert!(third.is_ok());
        drop(third);
        let _ = std::fs::remove_file(path);
    }
}
