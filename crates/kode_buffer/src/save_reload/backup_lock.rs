// @author kongweiguang
#![deny(unsafe_code)]

//! Advisory lock file guarding hot-exit backup directories across concurrent processes.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::SaveReloadError;

const LOCK_FILE_NAME: &str = ".kode-backup.lock";

/// Exclusive advisory lock owned for the lifetime of a hot-exit backup directory session.
#[derive(Debug)]
pub struct BackupDirLock {
    lock_path: PathBuf,
}

impl BackupDirLock {
    /// Attempts to acquire `<backup_dir>/.kode-backup.lock` exclusively via `create_new`.
    pub fn acquire(backup_dir: &Path) -> Result<Self, SaveReloadError> {
        fs::create_dir_all(backup_dir)?;
        let lock_path = backup_dir.join(LOCK_FILE_NAME);
        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(SaveReloadError::BackupLockContended);
            }
            Err(err) => return Err(err.into()),
        };
        let pid_text = format!("{}\n", std::process::id());
        let _ = file.write_all(pid_text.as_bytes());
        let _ = file.sync_all();
        Ok(Self { lock_path })
    }

    /// Returns the filesystem path of the active lock file.
    #[must_use]
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }
}

impl Drop for BackupDirLock {
    /// Releases the lock file best-effort when the owning session shuts down.
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock_path);
    }
}
