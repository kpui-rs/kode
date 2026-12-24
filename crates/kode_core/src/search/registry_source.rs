// @author kongweiguang

//! `DocumentRegistry`-backed search source with dirty-buffer overlay supremacy.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::services::document::{DocumentRegistry, ResourceKey};
use crate::workspace::{DirtyBufferSnapshot, FsEntry, WorkspaceFile, WorkspaceFs};

/// Search source that layers `DocumentRegistry` dirty buffers over a disk filesystem.
///
/// Dirty unsaved editor contents always supersede on-disk bytes during workspace search.
/// Closed files fall through to the underlying filesystem with streaming encoding detection.
#[derive(Debug)]
pub struct RegistrySearchSource {
    registry: Arc<Mutex<DocumentRegistry>>,
    disk: Arc<dyn WorkspaceFs>,
    root: PathBuf,
}

impl RegistrySearchSource {
    /// Creates a registry-overlay search source rooted at `root`.
    #[must_use]
    pub fn new(
        registry: Arc<Mutex<DocumentRegistry>>,
        disk: Arc<dyn WorkspaceFs>,
        root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            registry,
            disk,
            root: root.into(),
        }
    }

    /// Returns the shared document registry.
    #[must_use]
    pub fn registry(&self) -> &Arc<Mutex<DocumentRegistry>> {
        &self.registry
    }

    /// Resolves a workspace-relative path to a canonical native path.
    fn resolve_path(&self, relative_path: &str) -> Option<PathBuf> {
        let canonical_root = std::fs::canonicalize(&self.root).ok()?;
        let candidate =
            canonical_root.join(relative_path.replace('/', std::path::MAIN_SEPARATOR_STR));
        std::fs::canonicalize(candidate).ok()
    }

    /// Captures a dirty buffer snapshot for the given workspace-relative path.
    fn capture_dirty_snapshot(&self, relative_path: &str) -> Option<DirtyBufferSnapshot> {
        let canonical = self.resolve_path(relative_path)?;
        let registry = self.registry.lock().ok()?;
        let key = ResourceKey::File(canonical);
        let entry = registry.document_for_key(&key)?;
        if !entry.buffer().is_dirty() {
            return None;
        }
        let text = entry.buffer().read_text().ok()?;
        Some(DirtyBufferSnapshot::new(
            text,
            entry.buffer().revision().raw(),
        ))
    }
}

impl WorkspaceFs for RegistrySearchSource {
    /// Delegates directory listing to the underlying disk filesystem.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        self.disk.read_dir(relative_dir)
    }

    /// Reads a file, preferring dirty buffer contents over disk bytes.
    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        if let Some(snapshot) = self.capture_dirty_snapshot(relative_path) {
            return Ok(snapshot.content().as_bytes().to_vec());
        }
        self.disk.read_file(relative_path)
    }

    /// Opens a file for streaming search, preferring dirty buffer contents.
    fn open_file_for_search(&self, relative_path: &str) -> io::Result<Box<dyn WorkspaceFile>> {
        if let Some(snapshot) = self.capture_dirty_snapshot(relative_path) {
            return Ok(Box::new(io::Cursor::new(
                snapshot.content().as_bytes().to_vec(),
            )));
        }
        self.disk.open_file_for_search(relative_path)
    }

    /// Exposes the workspace root for streaming ignore-aware traversal.
    fn workspace_root(&self) -> Option<&Path> {
        Some(&self.root)
    }

    /// Returns an immutable dirty editor snapshot for this workspace path, if present.
    fn dirty_buffer_snapshot(&self, relative_path: &str) -> Option<DirtyBufferSnapshot> {
        self.capture_dirty_snapshot(relative_path)
    }

    /// Checks a dirty revision and runs a publication step under the registry lock.
    fn with_dirty_revision_current(
        &self,
        relative_path: &str,
        revision: u64,
        publish: &mut dyn FnMut(),
    ) -> bool {
        let Ok(registry) = self.registry.lock() else {
            return false;
        };
        let Some(canonical) = self.resolve_path(relative_path) else {
            return false;
        };
        let key = ResourceKey::File(canonical);
        let Some(entry) = registry.document_for_key(&key) else {
            return false;
        };
        if entry.buffer().revision().raw() == revision {
            publish();
            true
        } else {
            false
        }
    }
}
