// @author kongweiguang

//! Immutable filesystem read contexts and generation-bound directory preparation.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use super::generations::{DirectoryGeneration, DirectoryGenerationTracker};
use super::gitignore::{GitignoreMatcher, IgnoreTraversal};
use super::pool::{WorkspacePool, WorkspacePoolError};
use super::types::{FsEntry, WorkspaceError, WorkspaceFs, join_relative, normalize_relative_path};

/// Immutable I/O snapshot used to prepare an expansion away from the UI thread.
#[derive(Clone)]
pub struct WorkspaceIoContext {
    pub(super) fs: Arc<dyn WorkspaceFs>,
    pub(super) matcher: GitignoreMatcher,
    pub(super) generations: DirectoryGenerationTracker,
    pub(super) traversal: IgnoreTraversal,
}

impl fmt::Debug for WorkspaceIoContext {
    /// Formats captured policy without exposing filesystem internals.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkspaceIoContext")
            .field("matcher", &self.matcher)
            .field("traversal", &self.traversal)
            .finish_non_exhaustive()
    }
}

impl WorkspaceIoContext {
    /// Sets the shared Explorer ignore policy for this immutable snapshot.
    #[must_use]
    pub fn with_ignore_traversal(mut self, traversal: IgnoreTraversal) -> Self {
        self.traversal = traversal;
        self
    }

    /// Returns the ignore policy applied to prepared entries.
    #[must_use]
    pub const fn ignore_traversal(&self) -> IgnoreTraversal {
        self.traversal
    }

    /// Reads one directory using the generation current when legacy work begins execution.
    pub fn prepare_expansion(&self, directory: &str) -> Result<PreparedDirectory, WorkspaceError> {
        let directory = normalize_relative_path(directory)?;
        let generation = self
            .generations
            .current(Path::new(&directory))
            .unwrap_or(DirectoryGeneration::LEGACY);
        self.prepare_normalized(directory, generation)
    }

    /// Prepares one directory with an explicit request-time generation.
    fn prepare_expansion_with_generation(
        &self,
        directory: &str,
        generation: DirectoryGeneration,
    ) -> Result<PreparedDirectory, WorkspaceError> {
        let directory = normalize_relative_path(directory)?;
        self.prepare_normalized(directory, generation)
    }

    /// Reads direct children and nested ignore rules without mutating the live tree.
    fn prepare_normalized(
        &self,
        directory: String,
        generation: DirectoryGeneration,
    ) -> Result<PreparedDirectory, WorkspaceError> {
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
            join_relative(&directory, entry.name()).is_ok_and(|path| {
                !matcher.is_ignored_with_policy(&path, entry.is_dir(), self.traversal)
            })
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
            generation,
        })
    }
}

/// Request-time generation and immutable context for one asynchronous expansion.
#[derive(Clone, Debug)]
pub struct DirectoryExpansionRequest {
    context: WorkspaceIoContext,
    directory: String,
    generation: DirectoryGeneration,
}

impl DirectoryExpansionRequest {
    /// Captures the request generation before any worker starts.
    pub(super) fn new(
        context: WorkspaceIoContext,
        directory: String,
        generation: DirectoryGeneration,
    ) -> Self {
        Self {
            context,
            directory,
            generation,
        }
    }

    /// Returns the normalized directory requested by the caller.
    #[must_use]
    pub fn directory(&self) -> &str {
        &self.directory
    }

    /// Returns the generation that must still be current at publication.
    #[must_use]
    pub const fn generation(&self) -> DirectoryGeneration {
        self.generation
    }

    /// Executes the read while retaining the original request-time generation.
    pub fn prepare(&self) -> Result<PreparedDirectory, WorkspaceError> {
        self.context
            .prepare_expansion_with_generation(&self.directory, self.generation)
    }

    /// Executes on the shared bounded pool and returns a one-shot result receiver.
    pub fn prepare_with_pool(
        &self,
        pool: &WorkspacePool,
    ) -> Result<
        std::sync::mpsc::Receiver<Result<PreparedDirectory, WorkspaceError>>,
        WorkspacePoolError,
    > {
        let (sender, receiver) = std::sync::mpsc::channel();
        let request = self.clone();
        pool.execute(move || {
            let _ = sender.send(request.prepare());
        })?;
        Ok(receiver)
    }
}

/// Direct-child directory listing prepared without changing the live tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedDirectory {
    pub(super) directory: String,
    pub(super) entries: Vec<FsEntry>,
    pub(super) ignore_contents: Option<String>,
    pub(super) generation: DirectoryGeneration,
}

impl PreparedDirectory {
    /// Returns the directory whose children were read.
    #[must_use]
    pub fn directory(&self) -> &str {
        &self.directory
    }

    /// Returns the request generation captured for this listing.
    #[must_use]
    pub const fn generation(&self) -> DirectoryGeneration {
        self.generation
    }

    /// Returns the direct-child projection produced by the legacy filesystem trait.
    #[must_use]
    pub fn entries(&self) -> &[FsEntry] {
        &self.entries
    }

    /// Returns nested `.gitignore` contents when one was read.
    #[must_use]
    pub fn ignore_contents(&self) -> Option<&str> {
        self.ignore_contents.as_deref()
    }
}
