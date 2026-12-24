// @author kongweiguang

//! Per-directory request generations for stale asynchronous expansion rejection.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Monotonic generation assigned to one directory-expansion request.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DirectoryGeneration(u64);

impl DirectoryGeneration {
    /// Legacy prepared listings have no request generation and are accepted only when untracked.
    pub const LEGACY: Self = Self(0);

    /// Returns the raw generation number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns whether this is the compatibility-only zero generation.
    #[must_use]
    pub const fn is_legacy(self) -> bool {
        self.0 == 0
    }
}

/// Generation counter exhaustion for one directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryGenerationError {
    directory: PathBuf,
}

impl DirectoryGenerationError {
    /// Creates an exhaustion error for the affected directory.
    #[must_use]
    fn new(directory: &Path) -> Self {
        Self {
            directory: directory.to_path_buf(),
        }
    }

    /// Returns the directory whose generation space was exhausted.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }
}

impl std::fmt::Display for DirectoryGenerationError {
    /// Formats the exhausted native directory for display.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "directory generation exhausted: {}",
            self.directory.display()
        )
    }
}

impl std::error::Error for DirectoryGenerationError {}

/// Cloneable shared generation registry used by UI and worker snapshots.
#[derive(Clone, Debug, Default)]
pub struct DirectoryGenerationTracker {
    state: Arc<Mutex<GenerationState>>,
}

/// Live directory generations plus a high-water mark retained across `forget`.
#[derive(Debug, Default)]
struct GenerationState {
    current: HashMap<PathBuf, u64>,
    next_generation: u64,
}

impl DirectoryGenerationTracker {
    /// Creates an empty generation registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Advances one directory and returns the generation owned by the new request.
    pub fn begin(&self, directory: &Path) -> Result<DirectoryGeneration, DirectoryGenerationError> {
        let mut state = lock(&self.state);
        state.next_generation = state
            .next_generation
            .checked_add(1)
            .ok_or_else(|| DirectoryGenerationError::new(directory))?;
        let generation = DirectoryGeneration(state.next_generation);
        state
            .current
            .insert(generation_key(directory), generation.raw());
        Ok(generation)
    }

    /// Returns the current nonzero generation for a directory, if any request exists.
    #[must_use]
    pub fn current(&self, directory: &Path) -> Option<DirectoryGeneration> {
        let state = lock(&self.state);
        state
            .current
            .get(&generation_key(directory))
            .copied()
            .map(DirectoryGeneration)
            .filter(|generation| !generation.is_legacy())
    }

    /// Returns whether a completed result still owns the latest request generation.
    #[must_use]
    pub fn is_current(&self, directory: &Path, generation: DirectoryGeneration) -> bool {
        !generation.is_legacy() && self.current(directory) == Some(generation)
    }

    /// Retires the live entry without rewinding the shared generation high-water mark.
    pub fn forget(&self, directory: &Path) {
        let _ = lock(&self.state).current.remove(&generation_key(directory));
    }
}

/// Normalizes native path keys with ASCII case folding only on case-insensitive Windows.
fn generation_key(directory: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in directory.components() {
        #[cfg(windows)]
        normalized.push(component.as_os_str().to_ascii_lowercase());
        #[cfg(not(windows))]
        normalized.push(component.as_os_str());
    }
    normalized
}

/// Recovers registry state after unrelated worker panics without introducing a panic path.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use super::{DirectoryGeneration, DirectoryGenerationTracker};
    use std::path::Path;

    /// Verifies that only the newest asynchronous directory result remains publishable.
    #[test]
    fn stale_directory_generations_are_rejected() {
        let tracker = DirectoryGenerationTracker::new();
        let directory = Path::new("src");
        let first = tracker
            .begin(directory)
            .unwrap_or_else(|error| panic!("generation failed: {error}"));
        let second = tracker
            .begin(directory)
            .unwrap_or_else(|error| panic!("generation failed: {error}"));
        assert!(first.raw() < second.raw());
        assert!(!tracker.is_current(directory, first));
        assert!(tracker.is_current(directory, second));
        assert!(!tracker.is_current(directory, DirectoryGeneration::LEGACY));
        #[cfg(windows)]
        assert!(tracker.is_current(Path::new("SRC"), second));
        tracker.forget(directory);
        assert!(!tracker.is_current(directory, second));
    }

    /// Verifies that remove-and-recreate cycles can never revive a stale generation.
    #[test]
    fn forget_preserves_the_generation_high_water_mark() {
        let tracker = DirectoryGenerationTracker::new();
        let directory = Path::new("src");
        let retired = tracker
            .begin(directory)
            .unwrap_or_else(|error| panic!("generation failed: {error}"));
        tracker.forget(directory);
        let recreated = tracker
            .begin(directory)
            .unwrap_or_else(|error| panic!("generation failed: {error}"));
        assert!(recreated.raw() > retired.raw());
        assert!(!tracker.is_current(directory, retired));
        assert!(tracker.is_current(directory, recreated));
    }
}
