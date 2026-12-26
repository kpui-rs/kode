// @author kongweiguang
#![deny(unsafe_code)]

//! Shell-free executable task descriptors returned by task providers.

use super::workspace_uri::WorkspaceUri;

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

/// Failure to enumerate or authorize a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskError {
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

    /// Confirms providers preserve the executable and its separate argument vector.
    #[test]
    fn task_provider_returns_shell_free_descriptor() {
        let workspace = match WorkspaceUri::parse("file:///repo") {
            Ok(uri) => uri,
            Err(error) => panic!("unexpected URI error: {error:?}"),
        };
        let task = match BuildTask.tasks(&workspace) {
            Ok(mut tasks) => tasks.remove(0),
            Err(error) => panic!("unexpected task error: {error:?}"),
        };
        assert_eq!(task.executable, "cargo");
        assert_eq!(task.arguments, ["build"]);
    }
}
