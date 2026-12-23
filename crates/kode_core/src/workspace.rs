// @author kongweiguang

//! Workspace filesystem projection, Gitignore matching, and quick-open indexing.

mod debounce;
mod gitignore;
mod io;
mod quick_open;
mod tree;
mod types;

pub use debounce::FsChangeDebouncer;
pub use gitignore::GitignoreMatcher;
pub use io::{PreparedDirectory, WorkspaceIoContext};
pub use quick_open::{QuickOpenError, QuickOpenIndex, QuickOpenMatch};
pub use tree::WorkspaceTree;
pub use types::{
    FsChangeEvent, FsEntry, GitFileStatus, StdWorkspaceFs, WorkspaceEntry, WorkspaceError,
    WorkspaceFs,
};
