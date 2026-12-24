// @author kongweiguang
#![deny(unsafe_code)]

//! Per-user recovery directory and generation-numbered stream path derivation.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::DocumentId;
use crate::buffer::mmap_paged::{FNV_OFFSET, fnv1a_update};

use super::WalGeneration;

/// Fully resolved paths for one document's exclusive recovery stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryPaths {
    directory: PathBuf,
    prefix: String,
}

impl RecoveryPaths {
    /// Resolves paths beneath the current user's OS recovery directory.
    pub fn for_document(target: &Path, id: DocumentId) -> io::Result<Self> {
        Self::with_root(&default_recovery_root()?, target, id)
    }

    /// Resolves paths beneath an explicit recovery root, primarily for isolated tests.
    pub fn with_root(root: &Path, target: &Path, id: DocumentId) -> io::Result<Self> {
        let absolute = absolute_normal(target)?;
        let workspace = absolute.parent().unwrap_or_else(|| Path::new("."));
        let directory = root.join(hash_path(workspace));
        let document_hash = hash_path(&absolute);
        Ok(Self {
            directory,
            prefix: format!("{}-{document_hash}", id.raw()),
        })
    }

    /// Returns the per-workspace recovery directory.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Returns the atomically replaced stream manifest path.
    #[must_use]
    pub fn manifest_path(&self) -> PathBuf {
        self.directory.join(format!("{}.manifest", self.prefix))
    }

    /// Returns the per-stream exclusive lock path.
    #[must_use]
    pub fn lock_path(&self) -> PathBuf {
        self.directory.join(format!("{}.lock", self.prefix))
    }

    /// Returns one generation-numbered journal path.
    #[must_use]
    pub fn journal_path(&self, generation: WalGeneration) -> PathBuf {
        self.directory
            .join(format!("{}-{:016x}.journal", self.prefix, generation.raw()))
    }

    /// Alias for `journal_path` emphasizing the generation-numbered wire layout.
    #[must_use]
    pub fn generation_journal_path(&self, generation: WalGeneration) -> PathBuf {
        self.journal_path(generation)
    }

    /// Returns the unnumbered legacy path inspected for KODEJ02 migration prompts.
    #[must_use]
    pub fn legacy_journal_path(&self) -> PathBuf {
        self.directory.join(format!("{}.journal", self.prefix))
    }

    /// Creates the per-workspace directory without touching any stream file.
    pub fn create_directory(&self) -> io::Result<()> {
        std::fs::create_dir_all(&self.directory)
    }
}

/// Returns the OS-specific base directory before the workspace hash component.
pub fn default_recovery_root() -> io::Result<PathBuf> {
    #[cfg(test)]
    {
        if let Some(root) = std::env::var_os("KODE_RECOVERY_ROOT").filter(|value| !value.is_empty())
        {
            return Ok(PathBuf::from(root));
        }
        Ok(std::env::temp_dir().join(format!("kode-recovery-unit-tests-{}", std::process::id())))
    }
    #[cfg(not(test))]
    {
        recovery_root_with(|key| std::env::var_os(key))
    }
}

/// Resolves the OS-specific root through an injectable environment map.
pub fn recovery_root_with<F>(mut environment: F) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    if let Some(root) = environment("KODE_RECOVERY_ROOT").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(root));
    }
    #[cfg(windows)]
    {
        if let Some(root) = environment("LOCALAPPDATA").filter(|value| !value.is_empty()) {
            return Ok(PathBuf::from(root).join("Kode").join("recovery"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        let home = required_home(&mut environment)?;
        return Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Kode")
            .join("recovery"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(state) = environment("XDG_STATE_HOME").filter(|value| !value.is_empty()) {
            return Ok(PathBuf::from(state).join("kode").join("recovery"));
        }
        let home = required_home(&mut environment)?;
        return Ok(PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("kode")
            .join("recovery"));
    }
    #[cfg(not(any(windows, unix)))]
    {
        let home = required_home(&mut environment)?;
        return Ok(PathBuf::from(home).join(".kode").join("recovery"));
    }
    #[cfg(windows)]
    {
        let home = required_home(&mut environment)?;
        Ok(PathBuf::from(home)
            .join("AppData")
            .join("Local")
            .join("Kode")
            .join("recovery"))
    }
}

#[cfg(any(windows, unix))]
fn required_home<F>(environment: &mut F) -> io::Result<OsString>
where
    F: FnMut(&str) -> Option<OsString>,
{
    environment("HOME")
        .or_else(|| environment("USERPROFILE"))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "user home directory is unavailable",
            )
        })
}

#[cfg(not(any(windows, unix)))]
fn required_home<F>(environment: &mut F) -> io::Result<OsString>
where
    F: FnMut(&str) -> Option<OsString>,
{
    environment("HOME")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "user home directory is unavailable",
            )
        })
}

/// Returns a stable lowercase hash for a document's normalized parent directory.
#[must_use]
pub fn workspace_hash(target: &Path) -> String {
    let absolute = std::path::absolute(target).unwrap_or_else(|_| target.to_path_buf());
    let normalized = std::fs::canonicalize(&absolute).unwrap_or(absolute);
    hash_path(normalized.parent().unwrap_or_else(|| Path::new(".")))
}

fn absolute_normal(target: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(target)?;
    Ok(std::fs::canonicalize(&absolute).unwrap_or(absolute))
}

fn hash_path(path: &Path) -> String {
    let mut hash = FNV_OFFSET;
    let text = path.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    let text = text.to_lowercase();
    hash = fnv1a_update(hash, text.as_bytes());
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::RecoveryPaths;
    #[cfg(all(unix, not(target_os = "macos")))]
    use super::recovery_root_with;
    use crate::DocumentId;
    #[cfg(all(unix, not(target_os = "macos")))]
    use std::ffi::OsString;
    use std::path::Path;

    #[test]
    fn explicit_root_contains_workspace_and_generation_components() {
        let target = Path::new("docs").join("note.txt");
        let paths = RecoveryPaths::with_root(Path::new("recovery"), &target, DocumentId::new(9))
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(paths.directory().starts_with("recovery"));
        assert!(
            paths
                .journal_path(super::WalGeneration::FIRST)
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with("0000000000000001.journal"))
        );
        assert_ne!(paths.manifest_path(), paths.lock_path());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn linux_state_home_and_fallback_are_exact() {
        let xdg =
            recovery_root_with(|key| (key == "XDG_STATE_HOME").then(|| OsString::from("/state")));
        assert_eq!(
            xdg.ok(),
            Some(Path::new("/state/kode/recovery").to_path_buf())
        );
        let fallback =
            recovery_root_with(|key| (key == "HOME").then(|| OsString::from("/home/test")));
        assert_eq!(
            fallback.ok(),
            Some(Path::new("/home/test/.local/state/kode/recovery").to_path_buf())
        );
    }
}
