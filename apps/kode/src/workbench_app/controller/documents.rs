// @author kongweiguang
#![deny(unsafe_code)]

//! Document open, edit, save, and active-projection refresh operations.

use kode_buffer::{ByteOffset, SaveOutcome, TextBuffer};

use super::super::editor::DocumentTab;
use super::super::util::{cursor_coordinates, next_document_id};
use super::KodeWorkbench;

impl KodeWorkbench {
    /// Opens one canonical file beneath the workspace root and recovers its latest complete WAL.
    pub(crate) fn open_file(&mut self, relative_path: &str) -> Result<(), String> {
        let requested = self.root.join(relative_path);
        let path = std::fs::canonicalize(&requested)
            .map_err(|error| format!("document could not be opened: {error}"))?;
        if !path.starts_with(&self.root) || !path.is_file() {
            return Err("document path is outside the active workspace".to_owned());
        }
        let id = next_document_id();
        let buffer = TextBuffer::open_recovering(&path, id)
            .map_err(|error| format!("document buffer could not be opened: {error}"))?;
        let relative = path
            .strip_prefix(&self.root)
            .map_err(|_| "document path is outside the active workspace".to_owned())?
            .to_string_lossy()
            .replace('\\', "/");
        self.documents
            .entry(relative.clone())
            .or_insert_with(|| DocumentTab::new(relative.clone(), buffer));
        self.active_document = Some(relative);
        self.refresh_active_document()
    }

    /// Applies one editor transaction and republishes dependent revisions from the host input path.
    #[allow(
        dead_code,
        reason = "The interactive editor host routes validated document edits through this owner."
    )]
    pub(crate) fn edit_active(
        &mut self,
        start: ByteOffset,
        end: ByteOffset,
        replacement: &str,
    ) -> Result<(), String> {
        let key = self
            .active_document
            .clone()
            .ok_or_else(|| "there is no active document".to_owned())?;
        let cursor = {
            let tab = self
                .documents
                .get_mut(&key)
                .ok_or_else(|| "active document state is unavailable".to_owned())?;
            tab.buffer_mut()
                .apply_edit(start, end, replacement)
                .map_err(|error| format!("document edit was rejected: {error}"))?;
            let cursor = cursor_coordinates(
                tab.buffer(),
                start.0.saturating_add(replacement.len() as u64),
            );
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
            if tab.buffer().metadata().path().is_some() {
                let _ = self.git.refresh_diff(tab.display_path(), tab.buffer());
            }
            cursor
        };
        if let Some((line, column)) = cursor {
            self.cursor_line = line;
            self.cursor_column = column;
        }
        self.git.refresh();
        Ok(())
    }

    /// Saves the active buffer through its delta WAL and five-phase durable publication state machine.
    pub(crate) fn save_active(&mut self) -> Result<SaveOutcome, String> {
        let key = self
            .active_document
            .clone()
            .ok_or_else(|| "there is no active document".to_owned())?;
        let outcome = {
            let tab = self
                .documents
                .get_mut(&key)
                .ok_or_else(|| "active document state is unavailable".to_owned())?;
            let outcome = tab
                .buffer_mut()
                .save()
                .map_err(|error| format!("document save failed: {error}"))?;
            if tab.buffer().metadata().path().is_some() {
                let _ = self.git.refresh_diff(tab.display_path(), tab.buffer());
            }
            outcome
        };
        self.git.refresh();
        Ok(outcome)
    }

    /// Refreshes all active-document projections after an open or a successful save.
    fn refresh_active_document(&mut self) -> Result<(), String> {
        let key = self
            .active_document
            .clone()
            .ok_or_else(|| "there is no active document".to_owned())?;
        {
            let tab = self
                .documents
                .get(&key)
                .ok_or_else(|| "active document state is unavailable".to_owned())?;
            self.editor.refresh(tab)?;
            let grammar_generation = self.editor.grammar_generation();
            self.lsp.refresh_stamp(tab.buffer(), grammar_generation)?;
            if tab.buffer().metadata().path().is_some() {
                let _ = self.git.refresh_diff(tab.display_path(), tab.buffer());
            }
        }
        self.git.refresh();
        Ok(())
    }
}
