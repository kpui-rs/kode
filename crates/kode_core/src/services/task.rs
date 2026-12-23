// @author kongweiguang
#![deny(unsafe_code)]

//! Executable task descriptors guarded by explicit workspace trust.

use super::workspace_uri::WorkspaceUri;

/// Current host trust decision for the workspace that owns a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceTrust {
    /// The user explicitly trusted this workspace for executable actions.
    Trusted,
    /// Executable actions are blocked until the user trusts the workspace.
    Untrusted,
}

/// An executable task declaration returned by a task provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskDescriptor {
    /// Stable task identifier within its provider namespace.
    pub id: String,
    /// Executable path or host-resolved executable name.
    pub executable: String,
    /// Argument vector; arguments are not joined into a shell command line.
    pub arguments: Vec<String>,
}

impl TaskDescriptor {
    /// Checks the explicit workspace trust decision before a host launch boundary.
    pub fn authorize_launch(&self, trust: WorkspaceTrust) -> Result<(), TaskError> {
        match trust {
            WorkspaceTrust::Trusted => Ok(()),
            WorkspaceTrust::Untrusted => Err(TaskError::WorkspaceTrustRequired),
        }
    }
}

/// Failure to enumerate or authorize a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskError {
    /// The workspace has not received explicit user trust.
    WorkspaceTrustRequired,
    /// The provider failed to construct its task descriptors.
    ProviderFailed,
}

/// Supplies task descriptors without launching them.
pub trait TaskProvider: core::fmt::Debug + Send + Sync {
    /// Returns task declarations for one normalized workspace address.
    fn tasks(&self, workspace: &WorkspaceUri) -> Result<Vec<TaskDescriptor>, TaskError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct BuildTask;

    impl TaskProvider for BuildTask {
        /// Returns one shell-free executable descriptor for the selected workspace.
        fn tasks(&self, _workspace: &WorkspaceUri) -> Result<Vec<TaskDescriptor>, TaskError> {
            Ok(vec![TaskDescriptor {
                id: "build".to_owned(),
                executable: "cargo".to_owned(),
                arguments: vec!["build".to_owned()],
            }])
        }
    }

    /// Confirms executable task launch is blocked until explicit trust is granted.
    #[test]
    fn untrusted_workspace_blocks_task_launch() {
        let workspace = match WorkspaceUri::parse("file:///repo") {
            Ok(uri) => uri,
            Err(error) => panic!("unexpected URI error: {error:?}"),
        };
        let task = match BuildTask.tasks(&workspace) {
            Ok(mut tasks) => tasks.remove(0),
            Err(error) => panic!("unexpected task error: {error:?}"),
        };
        assert_eq!(
            task.authorize_launch(WorkspaceTrust::Untrusted),
            Err(TaskError::WorkspaceTrustRequired)
        );
        assert!(task.authorize_launch(WorkspaceTrust::Trusted).is_ok());
    }
}
