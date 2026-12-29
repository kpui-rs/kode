// @author kongweiguang
#![deny(unsafe_code)]

//! Dirty-buffer and untitled-document search overlay layered over disk `WorkspaceFs`.
//!
//! Snapshots unsaved open buffers as immutable `Arc<str>` slices (skipping clean files in O(1))
//! and implements `WorkspaceFs` so `GlobalSearchEngine` searches live unsaved edits with exact
//! line/column coordinates without racing `DocumentRegistry`.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use kode_core::search::{RegistrySearchSource, SearchHit, SearchMode, SearchQuery, extract_clamped_snippet};
use kode_core::services::{DocumentId, DocumentRegistry, ResourceKey};
use kode_core::workspace::{DirtyBufferSnapshot, FsEntry, WorkspaceFile, WorkspaceFs};

/// Immutable snapshot of one open untitled document eligible for in-memory global search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UntitledSearchDoc {
    pub(crate) doc_id: DocumentId,
    pub(crate) label: String,
    pub(crate) text: Arc<str>,
    pub(crate) revision: u64,
}

/// Complete dirty-file + untitled overlay refreshed right before starting a search generation.
#[derive(Clone, Debug, Default)]
pub(crate) struct DirtyOverlaySnapshot {
    dirty_files: HashMap<String, DirtyBufferSnapshot>,
    untitled_docs: Vec<UntitledSearchDoc>,
    generation: u64,
}

impl DirtyOverlaySnapshot {
    /// Returns all snapshotted untitled documents.
    #[must_use]
    pub(crate) fn untitled_docs(&self) -> &[UntitledSearchDoc] {
        &self.untitled_docs
    }
}

/// Shared handle connecting `KodeWorkbench` snapshots to the background `DirtyOverlaySearchSource`.
#[derive(Clone, Debug, Default)]
pub(crate) struct DirtyOverlayHandle {
    state: Arc<RwLock<DirtyOverlaySnapshot>>,
}

impl DirtyOverlayHandle {
    /// Creates an empty dirty overlay handle.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Snapshots all dirty file-backed and untitled documents from `registry` rooted at `root`.
    ///
    /// Clean file-backed documents are skipped in O(1) without reading their buffer contents.
    pub(crate) fn sync_from_registry(&self, registry: &DocumentRegistry, root: &Path) {
        let canonical_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut dirty_files = HashMap::new();
        let mut untitled_docs = Vec::new();
        for entry in registry.documents() {
            match entry.resource_key() {
                ResourceKey::File(path) => {
                    if !entry.buffer().is_dirty() {
                        continue;
                    }
                    let Ok(text) = entry.buffer().read_text() else {
                        continue;
                    };
                    let revision = entry.buffer().revision().raw();
                    let rel = relative_path_under(&canonical_root, root, path)
                        .unwrap_or_else(|| normalize_rel_path(entry.display_path()));
                    if !rel.is_empty() {
                        dirty_files.insert(rel, DirtyBufferSnapshot::new(text, revision));
                    }
                }
                ResourceKey::Untitled(_) => {
                    let Ok(text) = entry.buffer().read_text() else {
                        continue;
                    };
                    let label = if entry.display_path().is_empty() {
                        format!("untitled-{}", entry.document_id().raw())
                    } else {
                        entry.display_path().to_owned()
                    };
                    untitled_docs.push(UntitledSearchDoc {
                        doc_id: entry.document_id(),
                        label,
                        text: Arc::from(text),
                        revision: entry.buffer().revision().raw(),
                    });
                }
                _ => {}
            }
        }
        if let Ok(mut guard) = self.state.write() {
            guard.generation = guard.generation.saturating_add(1);
            guard.dirty_files = dirty_files;
            guard.untitled_docs = untitled_docs;
        }
    }

    /// Returns a cloned snapshot of one dirty file path, if present.
    #[must_use]
    pub(crate) fn dirty_snapshot(&self, relative_path: &str) -> Option<DirtyBufferSnapshot> {
        let key = normalize_rel_path(relative_path);
        self.state
            .read()
            .ok()
            .and_then(|guard| guard.dirty_files.get(&key).cloned())
    }

    /// Returns a cloned snapshot of the current overlay metadata and untitled documents.
    #[must_use]
    pub(crate) fn snapshot(&self) -> DirtyOverlaySnapshot {
        self.state
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Runs `publish` only when the dirty revision remains current under the read lock.
    pub(crate) fn with_revision_current(
        &self,
        relative_path: &str,
        revision: u64,
        publish: &mut dyn FnMut(),
    ) -> bool {
        let key = normalize_rel_path(relative_path);
        let Ok(guard) = self.state.read() else {
            return false;
        };
        let Some(snap) = guard.dirty_files.get(&key) else {
            return false;
        };
        if snap.revision() == revision {
            publish();
            true
        } else {
            false
        }
    }

    /// Searches all snapshotted untitled documents for `query` with exact 1-based line/column.
    #[must_use]
    pub(crate) fn search_untitled_hits(&self, query: &SearchQuery) -> Vec<SearchHit> {
        if query.pattern.trim().is_empty() {
            return Vec::new();
        }
        let docs = match self.state.read() {
            Ok(guard) => guard.untitled_docs.clone(),
            Err(_) => return Vec::new(),
        };
        let mut hits = Vec::new();
        for doc in docs {
            collect_text_hits(&doc.label, &doc.text, query, &mut hits);
        }
        hits
    }
}

/// `WorkspaceFs` adapter layering a live `DirtyOverlayHandle` (and optional `RegistrySearchSource`)
/// over a workspace disk source so `GlobalSearchEngine` never reads stale bytes for dirty files.
#[derive(Debug)]
pub(crate) struct DirtyOverlaySearchSource {
    disk: Arc<dyn WorkspaceFs>,
    registry_source: Option<Arc<RegistrySearchSource>>,
    overlay: DirtyOverlayHandle,
    root: Option<PathBuf>,
}

impl DirtyOverlaySearchSource {
    /// Wraps a disk `WorkspaceFs` with a live dirty-buffer overlay handle.
    #[must_use]
    pub(crate) fn new(
        disk: Arc<dyn WorkspaceFs>,
        overlay: DirtyOverlayHandle,
        root: Option<PathBuf>,
    ) -> Self {
        let resolved_root = root.or_else(|| disk.workspace_root().map(Path::to_path_buf));
        Self {
            disk,
            registry_source: None,
            overlay,
            root: resolved_root,
        }
    }

    /// Wraps a `kode_core::search::RegistrySearchSource` directly alongside an untitled overlay.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_registry_source(
        registry_source: Arc<RegistrySearchSource>,
        overlay: DirtyOverlayHandle,
    ) -> Self {
        let root = registry_source.workspace_root().map(Path::to_path_buf);
        let disk: Arc<dyn WorkspaceFs> = registry_source.clone();
        Self {
            disk,
            registry_source: Some(registry_source),
            overlay,
            root,
        }
    }
}

impl WorkspaceFs for DirtyOverlaySearchSource {
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        self.disk.read_dir(relative_dir)
    }

    fn read_file(&self, relative_path: &str) -> io::Result<Vec<u8>> {
        if let Some(snap) = self.overlay.dirty_snapshot(relative_path) {
            return Ok(snap.content().as_bytes().to_vec());
        }
        if let Some(reg) = &self.registry_source {
            return reg.read_file(relative_path);
        }
        self.disk.read_file(relative_path)
    }

    fn open_file_for_search(&self, relative_path: &str) -> io::Result<Box<dyn WorkspaceFile>> {
        if let Some(snap) = self.overlay.dirty_snapshot(relative_path) {
            return Ok(Box::new(io::Cursor::new(
                snap.content().as_bytes().to_vec(),
            )));
        }
        if let Some(reg) = &self.registry_source {
            return reg.open_file_for_search(relative_path);
        }
        self.disk.open_file_for_search(relative_path)
    }

    fn workspace_root(&self) -> Option<&Path> {
        self.root.as_deref().or_else(|| self.disk.workspace_root())
    }

    fn dirty_buffer_snapshot(&self, relative_path: &str) -> Option<DirtyBufferSnapshot> {
        self.overlay
            .dirty_snapshot(relative_path)
            .or_else(|| self.registry_source.as_ref()?.dirty_buffer_snapshot(relative_path))
    }

    fn with_dirty_revision_current(
        &self,
        relative_path: &str,
        revision: u64,
        publish: &mut dyn FnMut(),
    ) -> bool {
        if self.overlay.dirty_snapshot(relative_path).is_some() {
            return self
                .overlay
                .with_revision_current(relative_path, revision, publish);
        }
        if let Some(reg) = &self.registry_source {
            return reg.with_dirty_revision_current(relative_path, revision, publish);
        }
        self.disk
            .with_dirty_revision_current(relative_path, revision, publish)
    }
}

/// Normalizes path separators to `/` and strips leading `./` prefixes.
#[must_use]
fn normalize_rel_path(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    let mut slice = replaced.as_str();
    while let Some(rest) = slice.strip_prefix("./") {
        slice = rest;
    }
    slice.trim_start_matches('/').to_owned()
}

/// Computes a normalized workspace-relative path using canonical or logical root prefixes.
fn relative_path_under(canonical_root: &Path, logical_root: &Path, file: &Path) -> Option<String> {
    let canonical_file = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    canonical_file
        .strip_prefix(canonical_root)
        .ok()
        .or_else(|| file.strip_prefix(logical_root).ok())
        .and_then(|rel| rel.to_str())
        .map(normalize_rel_path)
}

/// Collects literal or regex matches from an in-memory text buffer with exact 1-based line/col.
fn collect_text_hits(path: &str, text: &str, query: &SearchQuery, out: &mut Vec<SearchHit>) {
    let Ok(buffer) = kode_buffer::TextBuffer::new(text) else {
        return;
    };
    let buf_query = match query.mode() {
        SearchMode::Literal => kode_buffer::SearchQuery::Literal {
            needle: query.pattern.clone(),
            case_sensitive: query.case_sensitive,
        },
        SearchMode::Regex => kode_buffer::SearchQuery::Regex {
            pattern: query.pattern.clone(),
            case_sensitive: query.case_sensitive,
        },
    };
    let Ok(matches) = buf_query.find_all(&buffer, buffer.revision(), &kode_buffer::CancelToken::new())
    else {
        return;
    };
    let mut line_starts = vec![0_usize];
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }
    for m in matches {
        if out.len() >= kode_core::search::MAX_RETAINED_SEARCH_HITS {
            break;
        }
        let start = m.start().0 as usize;
        let end = m.end().0 as usize;
        if end > text.len() || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        if query.whole_word && !is_whole_word_match(text, start, end) {
            continue;
        }
        let line_idx = line_starts
            .partition_point(|&s| s <= start)
            .saturating_sub(1);
        let line_start = line_starts[line_idx];
        let line_end = line_starts
            .get(line_idx + 1)
            .map_or(text.len(), |&next| next);
        let raw_line = text[line_start..line_end].trim_end_matches(['\r', '\n']);
        let match_in_line_start = start.saturating_sub(line_start);
        let match_in_line_end = end.saturating_sub(line_start).min(raw_line.len());
        let (snippet, snippet_match_bytes) =
            extract_clamped_snippet(raw_line, match_in_line_start, match_in_line_end);
        out.push(SearchHit {
            path: path.to_owned(),
            line: (line_idx as u64) + 1,
            column: (match_in_line_start as u64) + 1,
            matched_text: text[start..end].to_owned(),
            snippet,
            snippet_match_bytes,
        });
    }
}

/// Verifies ASCII/Unicode word boundaries on both sides of `[start, end)`.
fn is_whole_word_match(text: &str, start: usize, end: usize) -> bool {
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let before_ok = text[..start].chars().next_back().is_none_or(|c| !is_word(c));
    let after_ok = text[end..].chars().next().is_none_or(|c| !is_word(c));
    before_ok && after_ok
}

#[cfg(test)]
#[path = "dirty_overlay_tests.rs"]
mod tests;
