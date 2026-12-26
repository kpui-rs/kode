// @author kongweiguang

//! Workspace filesystem projection, Gitignore matching, and quick-open indexing.

mod debounce;
mod exclude_filter;
mod file_ops;
mod generations;
mod gitignore;
mod identity;
mod io;
mod multi_root;
mod paging;
mod pool;
mod quick_open;
mod tree;
mod types;
mod watcher;

pub use debounce::{
    DEFAULT_MAX_LATENCY, DEFAULT_QUIET_PERIOD, FsBatch, FsChangeDebouncer, MAX_PENDING_EVENTS,
};
pub use exclude_filter::{
    FilesExcludeMatcher, filter_tree_paths_preserving_parents, matches_tree_filter,
};
pub use file_ops::{
    CopyOutcome, CreateKind, DeleteMode, DeleteOutcome, DeleteTarget, DirtyDocumentDelete,
    FileOpError, FileOpInterceptor, FileOpLifecycle, FileOperation, MoveCompletion, MoveOutcome,
    MoveRetention, NoopFileOpInterceptor, PathValidationError, PathValidationReason,
    PermanentDeleteConfirmation, RecoveryState, RenameOutcome, SharedFileOpInterceptor,
    deduplicate_delete_paths, rename_stem_selection, validate_dirty_delete_decision,
    validate_relative_path,
};
pub use generations::{DirectoryGeneration, DirectoryGenerationError, DirectoryGenerationTracker};
pub(crate) use gitignore::glob_matches;
pub use gitignore::{GitignoreMatcher, IgnoreTraversal};
pub use identity::{FileIdentity, FileKind, PhysicalFileId, TargetIdentitySnapshot};
pub use io::{DirectoryExpansionRequest, PreparedDirectory, WorkspaceIoContext};
pub use multi_root::{MAX_WORKSPACE_ROOTS, MultiRootError, MultiRootWorkspace, WorkspaceRootFolder};
pub use paging::{
    DEFAULT_DIRECTORY_PAGE_SIZE, DirectoryCursor, DirectoryPage, MAX_DIRECTORY_PAGE_SIZE,
    NativeFsEntry, enumerate_page,
};
pub use pool::{
    MAX_PENDING_WORKSPACE_JOBS, MAX_WORKSPACE_POOL_THREADS, WorkspacePool, WorkspacePoolError,
};
pub use quick_open::{QuickOpenError, QuickOpenIndex, QuickOpenMatch};
pub use tree::WorkspaceTree;
pub use types::{
    DirtyBufferSnapshot, FsChangeEvent, FsEntry, GitFileStatus, StdWorkspaceFs, WorkspaceEntry,
    WorkspaceError, WorkspaceFile, WorkspaceFs,
};
pub use watcher::{
    FsWatchBackend, MAX_WATCH_ENTRIES, OverflowReason, PollingFsWatchBackend, RESCAN_INTERVAL,
    WATCH_BACKOFF_MS, WATCH_COALESCE_MS, WATCH_MAX_DEFER_MS, WatchBatchOutcome, WatchPoll,
    WorkspaceWatcher, filter_watch_events, should_ignore_watch_path,
};
