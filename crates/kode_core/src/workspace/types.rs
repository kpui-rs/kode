// @author kongweiguang

//! Shared workspace filesystem records and host filesystem adapter.

use std::fmt;
use std::io::{self, Cursor, Read, Seek};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Git status displayed beside one workspace entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GitFileStatus {
    /// The file has no working-tree changes.
    #[default]
    Clean,
    /// The tracked file differs from its index or base revision.
    Modified,
    /// The file is newly staged or otherwise added.
    Added,
    /// The tracked file is deleted.
    Deleted,
    /// The file is not tracked by Git.
    Untracked,
    /// The file is ignored by Git rules.
    Ignored,
    /// The file has unresolved merge conflicts.
    Conflict,
}

impl GitFileStatus {
    /// Returns the compact explorer badge for this status, or `None` for clean files.
    #[must_use]
    pub const fn badge_text(self) -> Option<&'static str> {
        match self {
            Self::Clean => None,
            Self::Modified => Some("M"),
            Self::Added => Some("A"),
            Self::Deleted => Some("D"),
            Self::Untracked => Some("U"),
            Self::Ignored => Some("I"),
            Self::Conflict => Some("!"),
        }
    }
}

/// Metadata retained for one projected workspace path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub(super) path: String,
    pub(super) label: String,
    pub(super) is_dir: bool,
    pub(super) len: u64,
    pub(super) status: GitFileStatus,
}

impl WorkspaceEntry {
    /// Returns the normalized workspace-relative path.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns the display label without parent components.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Returns whether the entry is a directory.
    #[must_use]
    pub const fn is_dir(&self) -> bool {
        self.is_dir
    }

    /// Returns the cached file length.
    #[must_use]
    pub const fn byte_len(&self) -> u64 {
        self.len
    }

    /// Returns the current Git status.
    #[must_use]
    pub const fn status(&self) -> GitFileStatus {
        self.status
    }

    /// Returns the compact explorer badge for the current Git status.
    #[must_use]
    pub const fn badge_text(&self) -> Option<&'static str> {
        self.status.badge_text()
    }
}

/// One incremental filesystem notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FsChangeEvent {
    /// A new path appeared.
    Created(String),
    /// Existing path metadata or contents changed.
    Modified(String),
    /// A path disappeared.
    Removed(String),
    /// A path moved to a different normalized workspace-relative name.
    Renamed {
        /// Previous workspace-relative path.
        from: String,
        /// New workspace-relative path.
        to: String,
    },
}

/// One direct child returned by a workspace filesystem source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsEntry {
    name: String,
    is_dir: bool,
    len: u64,
}

impl FsEntry {
    /// Creates a filesystem entry from a UTF-8 child name and metadata summary.
    #[must_use]
    pub fn new(name: impl Into<String>, is_dir: bool, len: u64) -> Self {
        Self {
            name: name.into(),
            is_dir,
            len,
        }
    }

    /// Returns the child name without its parent path.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns whether the entry is a directory.
    #[must_use]
    pub const fn is_dir(&self) -> bool {
        self.is_dir
    }

    /// Returns the file length, or zero for directories when the source has no size.
    #[must_use]
    pub const fn byte_len(&self) -> u64 {
        self.len
    }
}

/// Immutable content and revision captured from one dirty editor buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirtyBufferSnapshot {
    content: Arc<str>,
    revision: u64,
}

impl DirtyBufferSnapshot {
    /// Creates a dirty-buffer snapshot that remains valid after later editor changes.
    #[must_use]
    pub fn new(content: impl Into<Arc<str>>, revision: u64) -> Self {
        Self {
            content: content.into(),
            revision,
        }
    }

    /// Returns the immutable UTF-8 document content.
    #[must_use]
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Returns the revision captured with this content.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }
}

/// Seekable file handle used by the bounded workspace search reader.
pub trait WorkspaceFile: Read + Seek + Send {}

impl<T: Read + Seek + Send> WorkspaceFile for T {}

/// Filesystem operations needed by lazy projection and background search.
pub trait WorkspaceFs: fmt::Debug + Send + Sync + 'static {
    /// Lists only direct children of a normalized relative directory.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>>;

    /// Reads one normalized relative file path.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>>;

    /// Opens one search file for bounded streaming reads.
    fn open_file_for_search(&self, relative_path: &str) -> io::Result<Box<dyn WorkspaceFile>> {
        Ok(Box::new(Cursor::new(self.read_file(relative_path)?)))
    }

    /// Returns a host path for streaming `ignore::WalkBuilder` traversal when available.
    fn workspace_root(&self) -> Option<&Path> {
        None
    }

    /// Returns an immutable dirty editor snapshot for this workspace path, if present.
    fn dirty_buffer_snapshot(&self, _relative_path: &str) -> Option<DirtyBufferSnapshot> {
        None
    }

    /// Checks a dirty revision and runs a small publication step.
    ///
    /// Mutable overlay providers should override this method and hold their revision lock while
    /// invoking `publish`; the default is a best-effort check for immutable sources.
    fn with_dirty_revision_current(
        &self,
        relative_path: &str,
        revision: u64,
        publish: &mut dyn FnMut(),
    ) -> bool {
        if self
            .dirty_buffer_snapshot(relative_path)
            .is_some_and(|snapshot| snapshot.revision() == revision)
        {
            publish();
            true
        } else {
            false
        }
    }

    /// Reads a file only when its actual size fits the caller's byte bound.
    fn read_file_bounded(
        &self,
        relative_path: &str,
        max_bytes: u64,
    ) -> io::Result<Option<Vec<u8>>> {
        let bytes = self.read_file(relative_path)?;
        let byte_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        Ok((byte_len <= max_bytes).then_some(bytes))
    }
}

/// Host filesystem implementation rooted at one workspace directory.
#[derive(Clone, Debug)]
pub struct StdWorkspaceFs {
    root: PathBuf,
}

impl StdWorkspaceFs {
    /// Creates a disk source rooted at `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Returns the configured workspace root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolves a normalized relative path without allowing it to escape the workspace root.
    fn resolve(&self, relative: &str) -> io::Result<PathBuf> {
        let normalized = normalize_relative_path(relative)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let mut path = self.root.clone();
        for component in normalized.split('/').filter(|part| !part.is_empty()) {
            path.push(component);
        }
        Ok(path)
    }
}

impl WorkspaceFs for StdWorkspaceFs {
    /// Reads metadata for direct regular files and directories, skipping symlinks and non-UTF-8 names.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        let path = self.resolve(relative_dir)?;
        let mut entries = Vec::new();
        for result in std::fs::read_dir(path)? {
            let entry = result?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let kind = entry.file_type()?;
            if kind.is_symlink() || (!kind.is_dir() && !kind.is_file()) {
                continue;
            }
            let len = if kind.is_file() {
                entry.metadata()?.len()
            } else {
                0
            };
            entries.push(FsEntry::new(name, kind.is_dir(), len));
        }
        Ok(entries)
    }

    /// Reads a regular file under the configured workspace root.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.resolve(relative_path)?)
    }

    /// Opens the regular file directly so global search can validate and scan it in bounded passes.
    fn open_file_for_search(&self, relative_path: &str) -> io::Result<Box<dyn WorkspaceFile>> {
        Ok(Box::new(std::fs::File::open(self.resolve(relative_path)?)?))
    }

    /// Exposes the configured root to the streaming ignore-aware directory walker.
    fn workspace_root(&self) -> Option<&Path> {
        Some(&self.root)
    }

    /// Checks metadata and reads at most one byte over the requested size limit.
    fn read_file_bounded(
        &self,
        relative_path: &str,
        max_bytes: u64,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut file = std::fs::File::open(self.resolve(relative_path)?)?;
        if file.metadata()?.len() > max_bytes {
            return Ok(None);
        }
        let read_limit = max_bytes.saturating_add(1);
        let mut bytes = Vec::new();
        file.by_ref().take(read_limit).read_to_end(&mut bytes)?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max_bytes {
            return Ok(None);
        }
        Ok(Some(bytes))
    }
}

/// Error returned when a workspace path or filesystem operation is invalid.
#[derive(Debug)]
pub enum WorkspaceError {
    /// A path was absolute, escaped its workspace, or contained an invalid child name.
    InvalidRelativePath(String),
    /// A disk or injected filesystem operation failed.
    Io {
        /// Relative path associated with the failed operation.
        path: String,
        /// Underlying operating-system error.
        source: io::Error,
    },
    /// The virtual tree rejected a validated projection edit.
    Tree(kpui::data::DataError),
    /// A directory request generation reached its non-wrapping upper bound.
    Generation(super::generations::DirectoryGenerationError),
}

impl WorkspaceError {
    /// Wraps an I/O error with the relative path being accessed.
    pub(super) fn io(path: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

impl fmt::Display for WorkspaceError {
    /// Formats a workspace failure with its operation path.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRelativePath(path) => write!(f, "invalid workspace path: {path}"),
            Self::Io { path, source } => write!(f, "workspace I/O failed for {path}: {source}"),
            Self::Tree(source) => write!(f, "workspace tree update failed: {source}"),
            Self::Generation(source) => source.fmt(f),
        }
    }
}

impl std::error::Error for WorkspaceError {
    /// Exposes wrapped I/O and virtual-tree errors to callers.
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Tree(source) => Some(source),
            Self::Generation(source) => Some(source),
            Self::InvalidRelativePath(_) => None,
        }
    }
}

impl From<super::generations::DirectoryGenerationError> for WorkspaceError {
    /// Preserves directory-generation exhaustion as a typed workspace failure.
    fn from(error: super::generations::DirectoryGenerationError) -> Self {
        Self::Generation(error)
    }
}

impl From<kpui::data::DataError> for WorkspaceError {
    /// Preserves the underlying `VirtualTree` error.
    fn from(error: kpui::data::DataError) -> Self {
        Self::Tree(error)
    }
}

/// Normalizes a workspace-relative path to slash-separated UTF-8 components.
pub(super) fn normalize_relative_path(path: &str) -> Result<String, WorkspaceError> {
    if path.contains('\0') {
        return Err(WorkspaceError::InvalidRelativePath(path.to_owned()));
    }
    let path = Path::new(path);
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                let Some(part) = part.to_str() else {
                    return Err(WorkspaceError::InvalidRelativePath(
                        path.to_string_lossy().into_owned(),
                    ));
                };
                if part.contains('/') || part.contains('\\') {
                    return Err(WorkspaceError::InvalidRelativePath(part.to_owned()));
                }
                parts.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(WorkspaceError::InvalidRelativePath(
                    path.to_string_lossy().into_owned(),
                ));
            }
        }
    }
    Ok(parts.join("/"))
}

/// Joins a normalized parent and one valid direct child name.
pub(super) fn join_relative(parent: &str, name: &str) -> Result<String, WorkspaceError> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(WorkspaceError::InvalidRelativePath(name.to_owned()));
    }
    if parent.is_empty() {
        Ok(name.to_owned())
    } else {
        Ok(format!("{parent}/{name}"))
    }
}

/// Returns the normalized parent directory of one workspace-relative path.
pub(super) fn parent_relative(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}
