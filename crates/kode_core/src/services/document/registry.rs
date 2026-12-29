// @author kongweiguang
#![deny(unsafe_code)]

//! Single authoritative ownership of logical resources, documents, and pane views.

mod types;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;

use kode_buffer::TextBuffer;

use crate::services::identity::DocumentId;

pub use types::{
    DocumentEntry, DocumentRegistryError, OpenDocument, ResourceId, ResourceKey, ViewEntry, ViewId,
};

/// Owns every open buffer and all identity allocations for one workbench.
#[derive(Debug)]
pub struct DocumentRegistry {
    next_document_id: u64,
    next_resource_id: u64,
    next_view_id: u64,
    resources: BTreeMap<ResourceKey, ResourceId>,
    documents: BTreeMap<ResourceId, DocumentEntry>,
    document_index: BTreeMap<DocumentId, ResourceId>,
    views: BTreeMap<ViewId, ViewEntry>,
    active_view: Option<ViewId>,
}

impl Default for DocumentRegistry {
    fn default() -> Self {
        Self {
            next_document_id: 1,
            next_resource_id: 1,
            next_view_id: 1,
            resources: BTreeMap::new(),
            documents: BTreeMap::new(),
            document_index: BTreeMap::new(),
            views: BTreeMap::new(),
            active_view: None,
        }
    }
}

impl DocumentRegistry {
    /// Creates an empty registry whose three independent allocators start at one.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocates a non-zero monotonic document identity, or the zero sentinel on exhaustion.
    pub fn allocate_document_id(&mut self) -> DocumentId {
        match Self::allocate_raw(&mut self.next_document_id) {
            Ok(raw) => DocumentId::new(raw),
            Err(_) => DocumentId::default(),
        }
    }

    /// Allocates a non-zero monotonic resource identity, or zero on exhaustion.
    pub fn allocate_resource_id(&mut self) -> ResourceId {
        match Self::allocate_raw(&mut self.next_resource_id) {
            Ok(raw) => ResourceId::new(raw),
            Err(_) => ResourceId::default(),
        }
    }

    /// Allocates a non-zero monotonic view identity, or zero on exhaustion.
    pub fn allocate_view_id(&mut self) -> ViewId {
        match Self::allocate_raw(&mut self.next_view_id) {
            Ok(raw) => ViewId::new(raw),
            Err(_) => ViewId::default(),
        }
    }

    /// Opens the singleton welcome resource under its explicit non-file identity.
    pub fn open_welcome(&mut self, text: &str) -> Result<OpenDocument, DocumentRegistryError> {
        self.open_memory(ResourceKey::Welcome, "Welcome", text)
    }

    /// Opens one caller-numbered untitled resource with a registry-owned buffer identity.
    pub fn open_untitled(
        &mut self,
        untitled_id: u64,
        text: &str,
    ) -> Result<OpenDocument, DocumentRegistryError> {
        if untitled_id == 0 {
            return Err(DocumentRegistryError::InvalidResource);
        }
        let label = format!("Untitled-{untitled_id}");
        self.open_memory(ResourceKey::Untitled(untitled_id), &label, text)
    }

    /// Opens a canonical file once; duplicate opens only add a view to the existing buffer.
    pub fn open_file(
        &mut self,
        path: impl AsRef<Path>,
        display_path: impl Into<String>,
    ) -> Result<OpenDocument, DocumentRegistryError> {
        let canonical = std::fs::canonicalize(path.as_ref())
            .map_err(|error| DocumentRegistryError::Io(error.to_string()))?;
        let key = ResourceKey::File(canonical.clone());
        if let Some(resource_id) = self.resources.get(&key).copied() {
            return self.open_view(resource_id);
        }
        let document_id = self.checked_document_id()?;
        let buffer_id = kode_buffer::DocumentId::new(document_id.raw());
        let buffer = TextBuffer::open_recovering(&canonical, buffer_id)?;
        self.insert_new(key, display_path.into(), document_id, buffer)
    }

    /// Adopts an off-thread opened `TextBuffer` whose identity came from `allocate_document_id`.
    ///
    /// Duplicate opens for the same canonical path focus the existing resource instead of
    /// registering a second buffer.
    pub fn adopt_open_file(
        &mut self,
        path: impl AsRef<Path>,
        display_path: impl Into<String>,
        buffer: TextBuffer,
    ) -> Result<OpenDocument, DocumentRegistryError> {
        let canonical = std::fs::canonicalize(path.as_ref())
            .map_err(|error| DocumentRegistryError::Io(error.to_string()))?;
        let key = ResourceKey::File(canonical);
        if let Some(resource_id) = self.resources.get(&key).copied() {
            return self.open_view(resource_id);
        }
        let raw_id = buffer.id().raw();
        let document_id = DocumentId::new(raw_id);
        if raw_id == 0 || self.document_index.contains_key(&document_id) {
            return Err(DocumentRegistryError::IdentityMismatch);
        }
        self.insert_new(key, display_path.into(), document_id, buffer)
    }

    /// Focuses an existing view of `canonical_path` without opening a duplicate tab.
    pub fn focus_existing_file(
        &mut self,
        canonical_path: &Path,
    ) -> Result<Option<OpenDocument>, DocumentRegistryError> {
        self.focus_existing_file_preferred(canonical_path, None)
    }

    /// Focuses an existing view of `canonical_path`, preferring `preferred_view` when it belongs
    /// to that document (for example, the view owned by the currently focused split pane).
    pub fn focus_existing_file_preferred(
        &mut self,
        canonical_path: &Path,
        preferred_view: Option<ViewId>,
    ) -> Result<Option<OpenDocument>, DocumentRegistryError> {
        let key = ResourceKey::File(canonical_path.to_path_buf());
        let Some(resource_id) = self.resources.get(&key).copied() else {
            return Ok(None);
        };
        let Some(doc) = self.documents.get(&resource_id) else {
            return Ok(None);
        };
        let doc_id = doc.document_id;
        let views = self.views_for_document(doc_id);
        let chosen = preferred_view
            .filter(|v| views.contains(v))
            .or_else(|| views.first().copied());
        if let Some(view_id) = chosen {
            self.focus_view(view_id)?;
            Ok(Some(OpenDocument::new(view_id, resource_id, doc_id, false)))
        } else {
            self.open_view(resource_id).map(Some)
        }
    }

    /// Focuses an existing view without changing document ownership.
    pub fn focus_view(&mut self, view_id: ViewId) -> Result<(), DocumentRegistryError> {
        if !self.views.contains_key(&view_id) {
            return Err(DocumentRegistryError::UnknownView(view_id));
        }
        self.active_view = Some(view_id);
        Ok(())
    }

    /// Closes one view and returns the document's remaining owner count.
    ///
    /// The entry remains available for reopen and is destroyed only with its owning registry.
    pub fn close_view(&mut self, view_id: ViewId) -> Result<usize, DocumentRegistryError> {
        let view = self
            .views
            .get(&view_id)
            .copied()
            .ok_or(DocumentRegistryError::UnknownView(view_id))?;
        let entry = self
            .documents
            .get_mut(&view.resource_id())
            .ok_or(DocumentRegistryError::IdentityMismatch)?;
        entry.view_count = entry
            .view_count
            .checked_sub(1)
            .ok_or(DocumentRegistryError::IdentityMismatch)?;
        let remaining = entry.view_count;
        self.views.remove(&view_id);
        if self.active_view == Some(view_id) {
            self.active_view = self
                .views
                .values()
                .find(|candidate| candidate.document_id() == view.document_id())
                .map(ViewEntry::view_id)
                .or_else(|| self.views.keys().next().copied());
        }
        Ok(remaining)
    }

    /// Rebinds a logical file key after rename while preserving both stable identities.
    pub fn rebind_file_path(
        &mut self,
        resource_id: ResourceId,
        new_path: impl AsRef<Path>,
        new_display_path: impl Into<String>,
    ) -> Result<DocumentId, DocumentRegistryError> {
        let canonical = std::fs::canonicalize(new_path.as_ref())
            .map_err(|error| DocumentRegistryError::Io(error.to_string()))?;
        let new_key = ResourceKey::File(canonical.clone());
        if self
            .resources
            .get(&new_key)
            .is_some_and(|existing| *existing != resource_id)
        {
            return Err(DocumentRegistryError::DuplicateResource(new_key));
        }
        let entry = self
            .documents
            .get_mut(&resource_id)
            .ok_or(DocumentRegistryError::UnknownResource(resource_id))?;
        if !matches!(entry.resource_key, ResourceKey::File(_)) {
            return Err(DocumentRegistryError::InvalidResource);
        }
        let old_key = entry.resource_key.clone();
        let document_id = entry.document_id;
        entry.buffer.rebind_logical_path(&canonical);
        entry.resource_key = new_key.clone();
        entry.display_path = new_display_path.into();
        self.resources.remove(&old_key);
        self.resources.insert(new_key, resource_id);
        Ok(document_id)
    }

    /// Returns the active view identity.
    #[must_use]
    pub const fn active_view(&self) -> Option<ViewId> {
        self.active_view
    }

    /// Returns the active view's ownership edge.
    #[must_use]
    pub fn active_view_entry(&self) -> Option<&ViewEntry> {
        self.active_view
            .and_then(|view_id| self.views.get(&view_id))
    }

    /// Returns the document shared by the active view.
    #[must_use]
    pub fn active_document_id(&self) -> Option<DocumentId> {
        self.active_view_entry().map(ViewEntry::document_id)
    }

    /// Returns the active document entry.
    #[must_use]
    pub fn active_document(&self) -> Option<&DocumentEntry> {
        self.active_document_id()
            .and_then(|document_id| self.document(document_id))
    }

    /// Returns the active document for a scoped mutation.
    pub fn active_document_mut(&mut self) -> Option<&mut DocumentEntry> {
        let document_id = self.active_document_id()?;
        self.document_mut(document_id)
    }

    /// Returns all views that currently own one document.
    #[must_use]
    pub fn views_for_document(&self, document_id: DocumentId) -> Vec<ViewId> {
        self.views
            .values()
            .filter(|view| view.document_id() == document_id)
            .map(ViewEntry::view_id)
            .collect()
    }

    /// Returns the first view owning `document_id` without allocating.
    #[must_use]
    pub fn first_view_for_document(&self, document_id: DocumentId) -> Option<ViewId> {
        self.views
            .values()
            .find(|view| view.document_id() == document_id)
            .map(ViewEntry::view_id)
    }

    /// Resolves a document identity to its authoritative entry.
    #[must_use]
    pub fn document(&self, document_id: DocumentId) -> Option<&DocumentEntry> {
        let resource_id = self.document_index.get(&document_id)?;
        self.documents.get(resource_id)
    }

    /// Resolves a mutable document without exposing the registry's indexes.
    pub fn document_mut(&mut self, document_id: DocumentId) -> Option<&mut DocumentEntry> {
        let resource_id = self.document_index.get(&document_id).copied()?;
        self.documents.get_mut(&resource_id)
    }

    /// Resolves a stable resource identity.
    #[must_use]
    pub fn resource(&self, resource_id: ResourceId) -> Option<&DocumentEntry> {
        self.documents.get(&resource_id)
    }

    /// Resolves a logical key without conflating it with its display label.
    #[must_use]
    pub fn document_for_key(&self, key: &ResourceKey) -> Option<&DocumentEntry> {
        let resource_id = self.resources.get(key)?;
        self.documents.get(resource_id)
    }

    /// Returns one view ownership edge.
    #[must_use]
    pub fn view(&self, view_id: ViewId) -> Option<&ViewEntry> {
        self.views.get(&view_id)
    }

    /// Iterates over every retained document in stable resource order.
    pub fn documents(&self) -> impl Iterator<Item = &DocumentEntry> {
        self.documents.values()
    }

    /// Returns the number of retained document buffers.
    #[must_use]
    pub fn document_count(&self) -> usize {
        self.documents.len()
    }

    /// Returns the number of live views.
    #[must_use]
    pub fn view_count(&self) -> usize {
        self.views.len()
    }

    /// Opens or focuses an in-memory resource using the authorized caller-ID constructor.
    fn open_memory(
        &mut self,
        key: ResourceKey,
        label: &str,
        text: &str,
    ) -> Result<OpenDocument, DocumentRegistryError> {
        if let Some(resource_id) = self.resources.get(&key).copied() {
            return self.open_view(resource_id);
        }
        let document_id = self.checked_document_id()?;
        let buffer_id = kode_buffer::DocumentId::new(document_id.raw());
        let buffer = TextBuffer::new_with_id(text, buffer_id)?;
        self.insert_new(key, label.to_string(), document_id, buffer)
    }

    /// Adds one view to an existing resource without constructing another buffer.
    /// Opens an additional independent view bound to an existing registered resource.
    pub fn open_view(
        &mut self,
        resource_id: ResourceId,
    ) -> Result<OpenDocument, DocumentRegistryError> {
        let view_id = self.checked_view_id()?;
        let entry = self
            .documents
            .get_mut(&resource_id)
            .ok_or(DocumentRegistryError::UnknownResource(resource_id))?;
        let document_id = entry.document_id;
        entry.view_count = entry
            .view_count
            .checked_add(1)
            .ok_or(DocumentRegistryError::IdExhausted)?;
        self.views
            .insert(view_id, ViewEntry::new(view_id, resource_id, document_id));
        self.active_view = Some(view_id);
        Ok(OpenDocument::new(view_id, resource_id, document_id, false))
    }

    /// Atomically publishes a new buffer, its resource key, and its first view.
    fn insert_new(
        &mut self,
        key: ResourceKey,
        label: String,
        document_id: DocumentId,
        buffer: TextBuffer,
    ) -> Result<OpenDocument, DocumentRegistryError> {
        let resource_id = self.checked_resource_id()?;
        let view_id = self.checked_view_id()?;
        let entry = DocumentEntry {
            resource_id,
            document_id,
            resource_key: key.clone(),
            display_path: label,
            buffer,
            view_count: 1,
        };
        self.resources.insert(key, resource_id);
        self.documents.insert(resource_id, entry);
        self.document_index.insert(document_id, resource_id);
        self.views
            .insert(view_id, ViewEntry::new(view_id, resource_id, document_id));
        self.active_view = Some(view_id);
        Ok(OpenDocument::new(view_id, resource_id, document_id, true))
    }

    /// Allocates through checked arithmetic so exhaustion never wraps to zero.
    fn allocate_raw(next: &mut u64) -> Result<u64, DocumentRegistryError> {
        let raw = *next;
        if raw == 0 {
            return Err(DocumentRegistryError::IdExhausted);
        }
        *next = raw
            .checked_add(1)
            .ok_or(DocumentRegistryError::IdExhausted)?;
        Ok(raw)
    }

    /// Allocates a document identity inside a fallible open transaction.
    fn checked_document_id(&mut self) -> Result<DocumentId, DocumentRegistryError> {
        Self::allocate_raw(&mut self.next_document_id).map(DocumentId::new)
    }

    /// Allocates a resource identity inside a fallible open transaction.
    fn checked_resource_id(&mut self) -> Result<ResourceId, DocumentRegistryError> {
        Self::allocate_raw(&mut self.next_resource_id).map(ResourceId::new)
    }

    /// Allocates a view identity inside a fallible open transaction.
    fn checked_view_id(&mut self) -> Result<ViewId, DocumentRegistryError> {
        Self::allocate_raw(&mut self.next_view_id).map(ViewId::new)
    }
}
