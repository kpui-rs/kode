// @author kongweiguang

//! Unit tests for the asynchronous Explorer controller.

use std::io;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::ExplorerController;
use kode_core::workspace::{FsEntry, WorkspaceFs, WorkspaceTree};

#[derive(Debug)]
struct MemoryFs;

impl WorkspaceFs for MemoryFs {
    /// Returns two fixed root children for the adapter lifecycle fixture.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        if relative_dir.is_empty() {
            Ok(vec![
                FsEntry::new("src", true, 0),
                FsEntry::new("main.rs", false, 10),
            ])
        } else {
            Ok(Vec::new())
        }
    }

    /// Returns a missing-file response because this fixture only tests directory projection.
    fn read_file(&self, _relative_path: &str) -> io::Result<Vec<u8>> {
        Err(io::Error::new(io::ErrorKind::NotFound, "missing file"))
    }
}

/// Mounts, polls one asynchronous expansion, emits a snapshot, then unmounts cleanly.
#[test]
fn explorer_mount_update_snapshot_and_unmount_lifecycle() {
    let workspace = WorkspaceTree::new("workspace", Arc::new(MemoryFs))
        .unwrap_or_else(|error| panic!("workspace could not mount: {error}"));
    let mut controller = ExplorerController::mount(workspace)
        .unwrap_or_else(|error| panic!("explorer could not mount: {error}"));
    assert_eq!(controller.snapshot().rows.len(), 1);
    controller
        .request_expand("")
        .unwrap_or_else(|error| panic!("root expansion was not queued: {error}"));
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline && controller.snapshot().rows.len() == 1 {
        let outcomes = controller.poll_updates();
        assert!(outcomes.iter().all(Result::is_ok));
        thread::yield_now();
    }
    let snapshot = controller.snapshot();
    assert_eq!(snapshot.rows.len(), 3);
    assert_eq!(
        controller
            .quick_open("main")
            .first()
            .map(|item| item.path.as_str()),
        Some("main.rs")
    );
    controller.unmount();
    assert!(!controller.is_mounted());
    assert!(controller.request_expand("").is_err());
}

#[derive(Debug)]
struct MutableIgnoreFs {
    ignore_generated: std::sync::atomic::AtomicBool,
}

impl WorkspaceFs for MutableIgnoreFs {
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        if relative_dir.is_empty() {
            Ok(vec![FsEntry::new("src", true, 0)])
        } else if relative_dir == "src" {
            Ok(vec![
                FsEntry::new("main.rs", false, 10),
                FsEntry::new("generated", true, 0),
            ])
        } else {
            Ok(Vec::new())
        }
    }

    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        if relative_path == ".gitignore"
            && self
                .ignore_generated
                .load(std::sync::atomic::Ordering::Acquire)
        {
            Ok(b"src/generated/\n".to_vec())
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "missing file"))
        }
    }
}

/// P1-11: toggling Show Ignored off refreshes root `.gitignore` before refreshing `src/`.
#[test]
fn p1_11_root_gitignore_refresh_precedes_loaded_child_directory() {
    let fs = Arc::new(MutableIgnoreFs {
        ignore_generated: std::sync::atomic::AtomicBool::new(false),
    });
    let mut workspace = WorkspaceTree::new("workspace", fs.clone())
        .unwrap_or_else(|error| panic!("workspace could not mount: {error}"));
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root expand failed: {error}"));
    workspace
        .expand_dir("src")
        .unwrap_or_else(|error| panic!("src expand failed: {error}"));
    let mut controller = ExplorerController::mount(workspace)
        .unwrap_or_else(|error| panic!("explorer could not mount: {error}"));
    assert!(
        controller
            .snapshot()
            .rows
            .iter()
            .any(|row| row.path == "src/generated")
    );

    controller
        .set_ignore_traversal(kode_core::workspace::IgnoreTraversal::BrowseIgnored)
        .unwrap_or_else(|error| panic!("toggle on failed: {error}"));
    let settle_on = Instant::now() + Duration::from_secs(2);
    while Instant::now() < settle_on {
        let _ = controller.poll_updates();
        if controller.pending.is_empty() && controller.pending_refresh.is_empty() {
            break;
        }
        thread::yield_now();
    }

    fs.ignore_generated
        .store(true, std::sync::atomic::Ordering::Release);
    controller
        .set_ignore_traversal(kode_core::workspace::IgnoreTraversal::RespectRules)
        .unwrap_or_else(|error| panic!("toggle off failed: {error}"));
    let settle_off = Instant::now() + Duration::from_secs(2);
    while Instant::now() < settle_off {
        let outcomes = controller.poll_updates();
        assert!(outcomes.iter().all(Result::is_ok));
        if controller.pending.is_empty() && controller.pending_refresh.is_empty() {
            break;
        }
        thread::yield_now();
    }

    let rows = controller.snapshot().rows;
    assert!(rows.iter().any(|row| row.path == "src/main.rs"));
    assert!(
        !rows.iter().any(|row| row.path == "src/generated"),
        "src/generated must not be republished after root .gitignore update: {rows:?}"
    );
}

#[derive(Debug)]
struct GatedRootIgnoreFs {
    ignore_generated: std::sync::atomic::AtomicBool,
    gate_next_root: std::sync::atomic::AtomicBool,
    entered: (std::sync::Mutex<bool>, std::sync::Condvar),
    release: (std::sync::Mutex<bool>, std::sync::Condvar),
}

impl GatedRootIgnoreFs {
    fn new() -> Self {
        Self {
            ignore_generated: std::sync::atomic::AtomicBool::new(false),
            gate_next_root: std::sync::atomic::AtomicBool::new(false),
            entered: (std::sync::Mutex::new(false), std::sync::Condvar::new()),
            release: (std::sync::Mutex::new(false), std::sync::Condvar::new()),
        }
    }

    fn wait_root_entered(&self) {
        let (lock, cv) = &self.entered;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !*guard {
            guard = cv
                .wait(guard)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn release_root(&self) {
        let (lock, cv) = &self.release;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = true;
        cv.notify_all();
    }
}

impl WorkspaceFs for GatedRootIgnoreFs {
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        if relative_dir.is_empty() {
            if self
                .gate_next_root
                .swap(false, std::sync::atomic::Ordering::AcqRel)
            {
                let (lock, cv) = &self.entered;
                let mut guard = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *guard = true;
                cv.notify_all();
                drop(guard);

                let (rel_lock, rel_cv) = &self.release;
                let mut rel_guard = rel_lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                while !*rel_guard {
                    rel_guard = rel_cv
                        .wait(rel_guard)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            }
            Ok(vec![FsEntry::new("src", true, 0)])
        } else if relative_dir == "src" {
            Ok(vec![
                FsEntry::new("main.rs", false, 10),
                FsEntry::new("generated", true, 0),
            ])
        } else {
            Ok(Vec::new())
        }
    }

    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        if relative_path == ".gitignore"
            && self
                .ignore_generated
                .load(std::sync::atomic::Ordering::Acquire)
        {
            Ok(b"src/generated/\n".to_vec())
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "missing file"))
        }
    }
}

/// P1-11: calling `request_expand("src")` while root refresh is in flight defers until root finishes.
#[test]
fn p1_11_request_expand_during_root_refresh_defers_until_root_completes() {
    let fs = Arc::new(GatedRootIgnoreFs::new());
    let mut workspace = WorkspaceTree::new("workspace", fs.clone())
        .unwrap_or_else(|error| panic!("workspace could not mount: {error}"));
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root expand failed: {error}"));
    let mut controller = ExplorerController::mount(workspace)
        .unwrap_or_else(|error| panic!("explorer could not mount: {error}"));

    controller
        .set_ignore_traversal(kode_core::workspace::IgnoreTraversal::BrowseIgnored)
        .unwrap_or_else(|error| panic!("toggle on failed: {error}"));
    let settle_on = Instant::now() + Duration::from_secs(2);
    while Instant::now() < settle_on {
        let _ = controller.poll_updates();
        if controller.pending.is_empty() && controller.pending_refresh.is_empty() {
            break;
        }
        thread::yield_now();
    }

    fs.ignore_generated
        .store(true, std::sync::atomic::Ordering::Release);
    fs.gate_next_root
        .store(true, std::sync::atomic::Ordering::Release);
    controller
        .set_ignore_traversal(kode_core::workspace::IgnoreTraversal::RespectRules)
        .unwrap_or_else(|error| panic!("toggle off failed: {error}"));
    fs.wait_root_entered();

    controller
        .request_expand("src")
        .unwrap_or_else(|error| panic!("request_expand(src) failed: {error}"));
    assert!(
        controller.pending_refresh.iter().any(|dir| dir == "src"),
        "src must be queued behind the in-flight root refresh"
    );
    assert!(
        !controller
            .pending
            .iter()
            .any(|item| item.directory == "src"),
        "src must not dispatch while root refresh is still in flight"
    );

    fs.release_root();
    let settle_off = Instant::now() + Duration::from_secs(2);
    while Instant::now() < settle_off {
        let outcomes = controller.poll_updates();
        assert!(outcomes.iter().all(Result::is_ok));
        if controller.pending.is_empty() && controller.pending_refresh.is_empty() {
            break;
        }
        thread::yield_now();
    }

    let rows = controller.snapshot().rows;
    assert!(rows.iter().any(|row| row.path == "src/main.rs"));
    assert!(
        !rows.iter().any(|row| row.path == "src/generated"),
        "src/generated must not be published when src expansion waits for root refresh: {rows:?}"
    );
}
