// @author kongweiguang

//! Immutable filesystem read contexts for asynchronous directory preparation.

use std::fmt;
use std::sync::Arc;

use super::gitignore::GitignoreMatcher;
use super::types::{FsEntry, WorkspaceError, WorkspaceFs, join_relative, normalize_relative_path};

/// Immutable I/O snapshot used to prepare an expansion away from the UI thread.
#[derive(Clone)]
pub struct WorkspaceIoContext {
    pub(super) fs: Arc<dyn WorkspaceFs>,
    pub(super) matcher: GitignoreMatcher,
}

impl fmt::Debug for WorkspaceIoContext {
    /// Formats the captured matcher without exposing filesystem internals.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkspaceIoContext")
            .field("matcher", &self.matcher)
            .finish_non_exhaustive()
    }
}

impl WorkspaceIoContext {
    /// Reads one directory's direct children and applies its current nested ignore rules.
    pub fn prepare_expansion(&self, directory: &str) -> Result<PreparedDirectory, WorkspaceError> {
        let directory = normalize_relative_path(directory)?;
        let ignore_path = join_relative(&directory, ".gitignore")?;
        let (matcher, ignore_contents) = match self.fs.read_file(&ignore_path) {
            Ok(bytes) => {
                let contents = String::from_utf8_lossy(&bytes).into_owned();
                let mut matcher = self.matcher.clone();
                matcher.add_file(&directory, &contents)?;
                (matcher, Some(contents))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut matcher = self.matcher.clone();
                matcher.remove_file(&directory)?;
                (matcher, None)
            }
            Err(error) => return Err(WorkspaceError::io(ignore_path, error)),
        };
        let mut entries = self
            .fs
            .read_dir(&directory)
            .map_err(|error| WorkspaceError::io(directory.clone(), error))?;
        entries.retain(|entry| {
            join_relative(&directory, entry.name())
                .is_ok_and(|path| !matcher.is_ignored(&path, entry.is_dir()))
        });
        entries.sort_by(|left, right| {
            right
                .is_dir()
                .cmp(&left.is_dir())
                .then_with(|| left.name().cmp(right.name()))
        });
        Ok(PreparedDirectory {
            directory,
            entries,
            ignore_contents,
        })
    }
}

/// Direct-child directory listing prepared without changing the live tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedDirectory {
    pub(super) directory: String,
    pub(super) entries: Vec<FsEntry>,
    pub(super) ignore_contents: Option<String>,
}

impl PreparedDirectory {
    /// Returns the directory whose children were read.
    #[must_use]
    pub fn directory(&self) -> &str {
        &self.directory
    }
}
