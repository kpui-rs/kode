// @author kongweiguang

//! Bounded native directory paging regression tests.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{DirectoryCursor, MAX_DIRECTORY_PAGE_SIZE, enumerate_page};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

/// Unique paging-test directory.
#[derive(Debug)]
struct TestDir(PathBuf);

impl TestDir {
    /// Creates one unique temporary directory.
    fn new() -> Self {
        let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "kode-paging-{}-{nanos}-{serial}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap_or_else(|error| panic!("mkdir: {error}"));
        Self(path)
    }

    /// Returns the test root.
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    /// Removes the unique test root.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Verifies bounded chunks cover every entry exactly once and terminate cleanly.
#[test]
fn paged_enumeration_is_bounded_without_duplicates_or_drops() {
    let temp = TestDir::new();
    let mut expected = Vec::new();
    for index in 0..37 {
        let name = OsString::from(format!("file-{index:02}.txt"));
        std::fs::write(temp.path().join(&name), [index as u8])
            .unwrap_or_else(|error| panic!("write: {error}"));
        expected.push(name);
    }
    expected.sort();
    let mut cursor = DirectoryCursor::new();
    let mut actual = Vec::new();
    let mut pages = 0;
    loop {
        let page = enumerate_page(temp.path(), &mut cursor, 7)
            .unwrap_or_else(|error| panic!("page: {error}"));
        assert!(page.len() <= 7);
        pages += 1;
        let done = page.is_done();
        for entry in page.into_entries() {
            actual.push(entry.name().to_os_string());
        }
        if done {
            break;
        }
        assert!(pages < 20, "paging did not terminate");
    }
    actual.sort();
    assert_eq!(pages, 6);
    assert_eq!(actual, expected);
    let final_page = enumerate_page(temp.path(), &mut cursor, 7)
        .unwrap_or_else(|error| panic!("final page: {error}"));
    assert!(final_page.is_done() && final_page.is_empty());
}

/// Rejects invalid bounds and cursor reuse across different directories.
#[test]
fn paging_rejects_invalid_bounds_and_cross_directory_cursor_reuse() {
    let temp = TestDir::new();
    let other = TestDir::new();
    let mut cursor = DirectoryCursor::new();
    assert!(enumerate_page(temp.path(), &mut cursor, 0).is_err());
    assert!(enumerate_page(temp.path(), &mut cursor, MAX_DIRECTORY_PAGE_SIZE + 1).is_err());
    let _ =
        enumerate_page(temp.path(), &mut cursor, 2).unwrap_or_else(|error| panic!("page: {error}"));
    assert!(enumerate_page(other.path(), &mut cursor, 2).is_err());
}

/// Rejects a cursor after directory mutation instead of silently duplicating or dropping entries.
#[test]
fn directory_mutation_invalidates_the_cursor() {
    let temp = TestDir::new();
    std::fs::write(temp.path().join("a.rs"), b"a").unwrap_or_else(|error| panic!("write: {error}"));
    std::fs::write(temp.path().join("b.rs"), b"b").unwrap_or_else(|error| panic!("write: {error}"));
    let mut cursor = DirectoryCursor::new();
    let _ = enumerate_page(temp.path(), &mut cursor, 1)
        .unwrap_or_else(|error| panic!("first page: {error}"));
    std::fs::write(temp.path().join("c.rs"), b"c").unwrap_or_else(|error| panic!("write: {error}"));
    let error = enumerate_page(temp.path(), &mut cursor, 1)
        .err()
        .unwrap_or_else(|| panic!("mutated cursor was accepted"));
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

/// Preserves arbitrary native Unix name bytes instead of requiring UTF-8 internally.
#[cfg(unix)]
#[test]
fn paging_preserves_non_utf8_native_names() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let temp = TestDir::new();
    let name = OsString::from_vec(vec![b'f', 0x80, b'.', b'r', b's']);
    std::fs::write(temp.path().join(&name), b"native")
        .unwrap_or_else(|error| panic!("write: {error}"));
    let mut cursor = DirectoryCursor::new();
    let page =
        enumerate_page(temp.path(), &mut cursor, 1).unwrap_or_else(|error| panic!("page: {error}"));
    assert_eq!(page.entries()[0].name().as_bytes(), name.as_bytes());
    assert!(page.entries()[0].display_label().contains('\u{fffd}'));
}
