// @author kongweiguang

//! Temporary-directory and deterministic interceptor support for lifecycle tests.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::TrashOutcome;

use crate::workspace::{CreateKind, FileKind, FileOpError, FileOpInterceptor};

static NEXT_TEST_DIR: AtomicU64 = AtomicU64::new(1);

/// Unique temporary directory removed after each test.
#[derive(Debug)]
pub(super) struct TestDir {
    path: PathBuf,
}

impl TestDir {
    /// Creates a unique test directory without external test dependencies.
    pub(super) fn new(label: &str) -> Self {
        for _ in 0..128 {
            let serial = NEXT_TEST_DIR.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos());
            let path = std::env::temp_dir().join(format!(
                "kode-c2-{label}-{}-{nanos}-{serial}",
                std::process::id()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("test directory creation failed: {error}"),
            }
        }
        panic!("test directory collision retries exhausted");
    }

    /// Returns the absolute temporary root.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Joins one native relative path to the temporary root.
    pub(super) fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.path.join(relative)
    }
}

impl Drop for TestDir {
    /// Removes only the unique test root after the test finishes.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Configured create failure with an optional nonempty-directory scribble.
#[derive(Clone, Debug)]
pub(super) struct CreateFailure {
    pub(super) target: PathBuf,
    pub(super) scribble: Option<PathBuf>,
}

/// Programmable operation failures used to exercise recovery state machines.
#[derive(Debug, Default)]
pub(super) struct Hooks {
    pub(super) create_failure: Mutex<Option<CreateFailure>>,
    pub(super) fail_first_rename: Mutex<Option<(PathBuf, PathBuf)>>,
    pub(super) fail_rename_to: Mutex<Option<PathBuf>>,
    pub(super) fail_rollback_to: Mutex<Option<PathBuf>>,
    pub(super) cross_volume: Mutex<Option<(PathBuf, PathBuf)>>,
    pub(super) trash_outcome: Mutex<Option<TrashOutcome>>,
    pub(super) fail_source_removal: AtomicBool,
    pub(super) removals: AtomicUsize,
}

impl Hooks {
    /// Returns the number of permanent removal attempts intercepted.
    pub(super) fn removal_count(&self) -> usize {
        self.removals.load(Ordering::Acquire)
    }
}

impl FileOpInterceptor for Hooks {
    /// Fails one configured create and optionally makes a new parent nonempty.
    fn before_create(&self, path: &Path, _kind: CreateKind) -> io::Result<()> {
        let failure = lock(&self.create_failure).clone();
        let Some(failure) = failure else {
            return Ok(());
        };
        if failure.target != path {
            return Ok(());
        }
        if let Some(scribble) = failure.scribble {
            std::fs::write(scribble, b"preserve me")?;
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "injected create failure",
        ))
    }

    /// Injects native, staged, rollback, and cross-volume rename failures independently.
    fn before_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if lock(&self.cross_volume).as_ref() == Some(&(from.to_path_buf(), to.to_path_buf())) {
            *lock(&self.cross_volume) = None;
            return Err(io::Error::from_raw_os_error(17));
        }
        if lock(&self.fail_first_rename).as_ref() == Some(&(from.to_path_buf(), to.to_path_buf())) {
            *lock(&self.fail_first_rename) = None;
            return Err(io::Error::other("injected native rename failure"));
        }
        if lock(&self.fail_rename_to).as_deref() == Some(to) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "injected destination conflict",
            ));
        }
        let staged = from
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(".kode-case-"));
        if staged && lock(&self.fail_rollback_to).as_deref() == Some(to) {
            return Err(io::Error::other("injected rollback failure"));
        }
        Ok(())
    }

    /// Fails source-retention removal while counting every permanent removal attempt.
    fn before_remove(&self, path: &Path, _kind: FileKind) -> io::Result<()> {
        self.removals.fetch_add(1, Ordering::AcqRel);
        let retention = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(".kode-source-"));
        if retention && self.fail_source_removal.load(Ordering::Acquire) {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected source delete failure",
            ))
        } else {
            Ok(())
        }
    }

    /// Returns the configured Trash result without invoking a real shell operation.
    fn trash(&self, _path: &Path) -> Option<TrashOutcome> {
        *lock(&self.trash_outcome)
    }

    /// Supplies deterministic entropy; unique test roots prevent cross-test collisions.
    fn recovery_entropy(&self) -> Result<[u8; 16], FileOpError> {
        Ok([0x5a; 16])
    }
}

/// Recovers test mutex state after a panic so failures remain readable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// Returns direct child names for exact case-sensitive assertions.
pub(super) fn child_names(root: &Path) -> Vec<OsString> {
    let mut names = std::fs::read_dir(root)
        .unwrap_or_else(|error| panic!("read_dir failed: {error}"))
        .map(|entry| {
            entry
                .unwrap_or_else(|error| panic!("directory entry failed: {error}"))
                .file_name()
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}
