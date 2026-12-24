// @author kongweiguang

//! Safe Explorer file operations with native paths and explicit recovery boundaries.

mod create;
mod delete;
mod digest;
mod manifest;
mod move_ops;
mod outcomes;
mod path;
mod protection;
mod rename;
mod transfer;
mod types;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::identity::TargetIdentitySnapshot;
pub use delete::{deduplicate_delete_paths, validate_dirty_delete_decision};
pub use outcomes::{CopyOutcome, MoveCompletion, MoveOutcome, MoveRetention};
pub use path::{
    PathValidationError, PathValidationReason, rename_stem_selection, validate_relative_path,
};
pub use types::{
    CreateKind, DeleteMode, DeleteOutcome, DeleteTarget, DirtyDocumentDelete, FileOpError,
    FileOpInterceptor, FileOperation, NoopFileOpInterceptor, PermanentDeleteConfirmation,
    RecoveryState, RenameOutcome, SharedFileOpInterceptor,
};

/// Root-bound lifecycle for Explorer mutations and their final identity checks.
#[derive(Clone)]
pub struct FileOpLifecycle {
    pub(super) root: PathBuf,
    pub(super) recovery_dir: Option<PathBuf>,
    pub(super) interceptor: SharedFileOpInterceptor,
}

impl std::fmt::Debug for FileOpLifecycle {
    /// Formats root and recovery scope without exposing interceptor internals.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FileOpLifecycle")
            .field("root", &self.root)
            .field("recovery_dir", &self.recovery_dir)
            .finish_non_exhaustive()
    }
}

impl FileOpLifecycle {
    /// Creates a lifecycle rooted at one workspace directory.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: absolute(root.into()),
            recovery_dir: None,
            interceptor: Arc::new(NoopFileOpInterceptor),
        }
    }

    /// Sets the active recovery directory that destructive operations must protect.
    #[must_use]
    pub fn with_recovery_dir(mut self, recovery_dir: impl Into<PathBuf>) -> Self {
        self.recovery_dir = Some(absolute(recovery_dir.into()));
        self
    }

    /// Installs a shared auditing or deterministic fault-injection boundary.
    #[must_use]
    pub fn with_interceptor(mut self, interceptor: SharedFileOpInterceptor) -> Self {
        self.interceptor = interceptor;
        self
    }

    /// Returns the absolute workspace root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the protected active recovery directory when configured.
    #[must_use]
    pub fn recovery_dir(&self) -> Option<&Path> {
        self.recovery_dir.as_deref()
    }

    /// Creates a file or directory, including missing parents, with partial-failure cleanup.
    pub fn create(&self, relative: &Path, kind: CreateKind) -> Result<PathBuf, FileOpError> {
        create::create(self, relative, kind)
    }

    /// Captures a pre-confirmation identity for one workspace-relative target.
    pub fn snapshot(&self, relative: &Path) -> Result<TargetIdentitySnapshot, FileOpError> {
        let absolute = self.resolve(relative, true)?;
        TargetIdentitySnapshot::capture(&absolute)
            .map_err(|error| FileOpError::io(FileOperation::Identity, &absolute, error))
    }

    /// Captures a delete target while still allowing protected-path rejection at execution.
    pub fn delete_target(&self, relative: &Path) -> Result<DeleteTarget, FileOpError> {
        let expected = self.snapshot(relative)?;
        Ok(DeleteTarget::new(relative.to_path_buf(), expected))
    }

    /// Renames within one parent, using staged recovery for case-only failures.
    pub fn rename(
        &self,
        old_relative: &Path,
        new_relative: &Path,
    ) -> Result<RenameOutcome, FileOpError> {
        rename::rename(self, old_relative, new_relative)
    }

    /// Deletes deduplicated targets through Trash or explicitly confirmed permanent removal.
    pub fn delete(
        &self,
        targets: &[DeleteTarget],
        mode: DeleteMode,
    ) -> Result<Vec<DeleteOutcome>, FileOpError> {
        delete::delete(self, targets, mode)
    }

    /// Copies one entry without following symbolic links or overwriting destinations.
    pub fn copy(
        &self,
        source_relative: &Path,
        destination_relative: &Path,
    ) -> Result<CopyOutcome, FileOpError> {
        transfer::copy(self, source_relative, destination_relative)
    }

    /// Moves one entry, using verified copy/publish/source-retention across volumes.
    pub fn move_path(
        &self,
        source_relative: &Path,
        destination_relative: &Path,
    ) -> Result<MoveOutcome, FileOpError> {
        move_ops::move_path(self, source_relative, destination_relative)
    }

    /// Resolves a validated path without performing I/O.
    pub(crate) fn resolve(
        &self,
        relative: &Path,
        allow_empty: bool,
    ) -> Result<PathBuf, FileOpError> {
        let normalized = path::validate_path(relative, allow_empty)?;
        Ok(self.root.join(normalized))
    }

    /// Resolves a mutation target and rejects protected paths and symlink ancestors.
    pub(crate) fn resolve_mutable(
        &self,
        relative: &Path,
        allow_empty: bool,
    ) -> Result<PathBuf, FileOpError> {
        let normalized = path::validate_path(relative, allow_empty)?;
        self.ensure_no_symlink_ancestors(&normalized)?;
        let absolute = self.root.join(&normalized);
        self.ensure_mutable(&normalized, &absolute)?;
        Ok(absolute)
    }

    /// Re-verifies a present snapshot immediately before a destructive step.
    pub(crate) fn verify_present(
        &self,
        expected: &TargetIdentitySnapshot,
    ) -> Result<(), FileOpError> {
        let path = expected.path();
        let verified = expected
            .verify_present()
            .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))?;
        if verified {
            Ok(())
        } else {
            Err(FileOpError::IdentityChanged(path.to_path_buf()))
        }
    }

    /// Re-verifies any snapshot, including an expected-missing destination.
    pub(crate) fn verify_snapshot(
        &self,
        expected: &TargetIdentitySnapshot,
    ) -> Result<(), FileOpError> {
        let path = expected.path();
        let verified = expected
            .verify()
            .map_err(|error| FileOpError::io(FileOperation::Identity, path, error))?;
        if verified {
            Ok(())
        } else {
            Err(FileOpError::IdentityChanged(path.to_path_buf()))
        }
    }

    /// Generates a random temporary sibling name without converting user paths to UTF-8.
    pub(crate) fn temporary_sibling(
        &self,
        path: &Path,
        prefix: &str,
    ) -> Result<PathBuf, FileOpError> {
        for _ in 0..8 {
            let entropy = self.interceptor.recovery_entropy()?;
            let suffix = hex(&entropy);
            let name = format!(".{prefix}-{suffix}");
            let candidate = path.with_file_name(name);
            match std::fs::symlink_metadata(&candidate) {
                Ok(_) => continue,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(candidate);
                }
                Err(error) => {
                    return Err(FileOpError::io(FileOperation::Move, &candidate, error));
                }
            }
        }
        Err(FileOpError::EntropyUnavailable(
            "temporary-name collision retries exhausted".to_string(),
        ))
    }

    /// Rejects existing symbolic-link parents so lexical containment cannot be redirected.
    fn ensure_no_symlink_ancestors(&self, relative: &Path) -> Result<(), FileOpError> {
        let Some(parent) = relative.parent() else {
            return Ok(());
        };
        let mut current = self.root.clone();
        for component in parent.components() {
            current.push(component.as_os_str());
            match std::fs::symlink_metadata(&current) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(PathValidationError::new(
                        relative,
                        PathValidationReason::SymlinkAncestor,
                    )
                    .into());
                }
                Ok(metadata) if !metadata.is_dir() => {
                    return Err(PathValidationError::new(
                        relative,
                        PathValidationReason::InvalidComponent,
                    )
                    .into());
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(error) => {
                    return Err(FileOpError::io(FileOperation::Identity, &current, error));
                }
            }
        }
        Ok(())
    }

    /// Enforces root, Git metadata, and active recovery protections component-wise.
    fn ensure_mutable(&self, relative: &Path, absolute: &Path) -> Result<(), FileOpError> {
        let git_component = relative.components().any(|component| {
            component
                .as_os_str()
                .as_encoded_bytes()
                .eq_ignore_ascii_case(b".git")
        });
        let recovery = self
            .recovery_dir
            .as_ref()
            .is_some_and(|root| path_starts_with(absolute, root));
        if relative.as_os_str().is_empty() || git_component || recovery {
            Err(FileOpError::ProtectedPath(absolute.to_path_buf()))
        } else {
            Ok(())
        }
    }
}

/// Returns a lowercase hex representation of recovery entropy.
fn hex(bytes: &[u8; 16]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        result.push(char::from(DIGITS[usize::from(byte >> 4)]));
        result.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    result
}

/// Makes configured roots absolute without requiring them to exist.
fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

/// Compares path ancestry using platform-appropriate ASCII case semantics.
pub(crate) fn path_starts_with(path: &Path, base: &Path) -> bool {
    let mut path_components = path.components();
    for base_component in base.components() {
        let Some(path_component) = path_components.next() else {
            return false;
        };
        if !os_str_eq(path_component.as_os_str(), base_component.as_os_str()) {
            return false;
        }
    }
    true
}

/// Compares native path components without lossy UTF-8 conversion.
pub(crate) fn os_str_eq(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
    #[cfg(windows)]
    {
        left.as_encoded_bytes()
            .eq_ignore_ascii_case(right.as_encoded_bytes())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

#[cfg(test)]
mod tests;
