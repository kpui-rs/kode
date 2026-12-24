// @author kongweiguang

//! Lazy native directory enumeration with hard-bounded pages and resumable cursors.

use std::ffi::{OsStr, OsString};
use std::fs::ReadDir;
use std::io;
use std::path::{Path, PathBuf};

use super::identity::{FileIdentity, FileKind};

/// Default number of direct children requested by Explorer expansion.
pub const DEFAULT_DIRECTORY_PAGE_SIZE: usize = 256;

/// Hard upper bound for one incremental directory page.
pub const MAX_DIRECTORY_PAGE_SIZE: usize = 4_096;

/// Native direct-child metadata; lossy UTF-8 is confined to the display-label helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeFsEntry {
    name: OsString,
    kind: FileKind,
    byte_len: u64,
}

impl NativeFsEntry {
    /// Captures one `ReadDir` entry without following a symbolic link.
    fn from_entry(entry: &std::fs::DirEntry) -> io::Result<Self> {
        let kind = FileKind::from_file_type(entry.file_type()?);
        let byte_len = if kind == FileKind::File {
            entry.metadata()?.len()
        } else {
            0
        };
        Ok(Self {
            name: entry.file_name(),
            kind,
            byte_len,
        })
    }

    /// Returns the exact native child name.
    #[must_use]
    pub fn name(&self) -> &OsStr {
        &self.name
    }

    /// Returns the entry kind without following links.
    #[must_use]
    pub const fn kind(&self) -> FileKind {
        self.kind
    }

    /// Returns the regular-file length, or zero for non-file entries.
    #[must_use]
    pub const fn byte_len(&self) -> u64 {
        self.byte_len
    }

    /// Returns whether this entry is a real directory.
    #[must_use]
    pub const fn is_dir(&self) -> bool {
        matches!(self.kind, FileKind::Directory)
    }

    /// Returns whether this entry is a symbolic link itself.
    #[must_use]
    pub const fn is_symlink(&self) -> bool {
        matches!(self.kind, FileKind::Symlink)
    }

    /// Returns a lossy label only at the UI display boundary.
    #[must_use]
    pub fn display_label(&self) -> String {
        self.name.to_string_lossy().into_owned()
    }
}

/// One bounded chunk and the end-of-directory marker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryPage {
    entries: Vec<NativeFsEntry>,
    done: bool,
}

impl DirectoryPage {
    /// Returns this page's bounded native entries.
    #[must_use]
    pub fn entries(&self) -> &[NativeFsEntry] {
        &self.entries
    }

    /// Consumes the page and returns its entries.
    #[must_use]
    pub fn into_entries(self) -> Vec<NativeFsEntry> {
        self.entries
    }

    /// Returns whether the operating-system iterator is exhausted.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.done
    }

    /// Returns the number of entries in this page.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns whether this page contains no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Resumable OS directory iterator bound to exactly one native directory path.
#[derive(Debug, Default)]
pub struct DirectoryCursor {
    directory: Option<PathBuf>,
    reader: Option<ReadDir>,
    identity: Option<FileIdentity>,
    finished: bool,
}

impl DirectoryCursor {
    /// Creates an unopened cursor for the first `enumerate_page` call.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the directory owned by this cursor after its first page.
    #[must_use]
    pub fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    /// Returns whether enumeration reached the end of the directory.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }
}

/// Enumerates at most `page_size` native entries without preallocating a full directory `Vec`.
///
/// A directory identity change invalidates the cursor; restart with a fresh cursor after that error.
pub fn enumerate_page(
    directory: &Path,
    cursor: &mut DirectoryCursor,
    page_size: usize,
) -> io::Result<DirectoryPage> {
    validate_page_size(page_size)?;
    open_cursor(directory, cursor)?;
    let mut entries = Vec::with_capacity(page_size.min(DEFAULT_DIRECTORY_PAGE_SIZE));
    while entries.len() < page_size && !cursor.finished {
        match next_entry(cursor)? {
            Some(entry) => entries.push(entry),
            None => finish_cursor(cursor),
        }
    }
    Ok(DirectoryPage {
        entries,
        done: cursor.finished,
    })
}

/// Rejects zero and oversized requests before allocating the output vector.
fn validate_page_size(page_size: usize) -> io::Result<()> {
    if page_size == 0 || page_size > MAX_DIRECTORY_PAGE_SIZE {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "directory page size must be in 1..=4096",
        ))
    } else {
        Ok(())
    }
}

/// Opens a new cursor or validates that an existing cursor targets the same directory.
fn open_cursor(directory: &Path, cursor: &mut DirectoryCursor) -> io::Result<()> {
    if let Some(known) = &cursor.directory {
        if known != directory {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "directory cursor belongs to a different path",
            ));
        }
        let actual = FileIdentity::capture(directory).map_err(|error| {
            io::Error::new(error.kind(), format!("directory identity failed: {error}"))
        })?;
        if cursor.identity.as_ref() != Some(&actual) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "directory changed during paged enumeration; restart the cursor",
            ));
        }
        return Ok(());
    }
    let before = FileIdentity::capture(directory)?;
    let reader = std::fs::read_dir(directory)?;
    let after = FileIdentity::capture(directory)?;
    if before != after {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "directory changed while opening the paging cursor",
        ));
    }
    cursor.directory = Some(directory.to_path_buf());
    cursor.reader = Some(reader);
    cursor.identity = Some(after);
    cursor.finished = false;
    Ok(())
}

/// Reads one native entry or marks the cursor finished at end of iteration.
fn next_entry(cursor: &mut DirectoryCursor) -> io::Result<Option<NativeFsEntry>> {
    if cursor.finished {
        return Ok(None);
    }
    let next = match cursor.reader.as_mut() {
        Some(reader) => reader.next(),
        None => None,
    };
    match next {
        Some(Ok(entry)) => NativeFsEntry::from_entry(&entry).map(Some),
        Some(Err(error)) => Err(error),
        None => Ok(None),
    }
}

/// Releases the OS iterator as soon as exhaustion is observed.
fn finish_cursor(cursor: &mut DirectoryCursor) {
    cursor.reader = None;
    cursor.finished = true;
}

#[cfg(test)]
mod tests;
