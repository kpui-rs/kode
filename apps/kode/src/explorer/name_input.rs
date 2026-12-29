// @author kongweiguang
#![deny(unsafe_code)]

//! Inline editable `NameInput` state for Explorer `F2` Rename, New File, and New Folder.

use std::path::Path;

use kode_core::workspace::{FileOpLifecycle, validate_relative_path};
#[cfg(test)]
use kode_core::workspace::CreateKind;

use super::ops::{PathRewrite, plan_rename};

/// Identifies which inline Explorer tree row operation owns the active `NameInput`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NameInputMode {
    Rename {
        target_path: String,
        is_dir: bool,
    },
    #[cfg(test)]
    Create {
        base_dir: String,
        is_dir: bool,
    },
}

/// Validated filesystem plan produced before mutating disk from `NameInputState`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NameInputPlan {
    Rename { old_path: String, new_path: String },
    #[cfg(test)]
    Create { rel_path: String, is_dir: bool },
}

/// Outcome emitted after committing an inline `NameInputState` session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NameInputOutcome {
    NoChange,
    Renamed(PathRewrite),
    #[cfg(test)]
    Created { rel_path: String, is_dir: bool },
}

/// Editable single-line input embedded directly inside an Explorer tree row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NameInputState {
    mode: NameInputMode,
    text: String,
    cursor: usize,
    anchor: usize,
    error: Option<String>,
    workspace_gen: u64,
    select_all_toggle: bool,
}

impl NameInputState {
    /// Creates an inline rename editor pre-selecting the stem before extension.
    ///
    /// Dotfiles without an extra extension (e.g. `.gitignore`) select the entire name.
    #[must_use]
    pub(crate) fn for_rename(
        target_path: String,
        is_dir: bool,
        workspace_gen: u64,
    ) -> Self {
        let leaf = target_path
            .rsplit('/')
            .next()
            .unwrap_or(&target_path)
            .to_owned();
        let (sel_start, sel_end) = stem_selection_range(&leaf, is_dir);
        Self {
            mode: NameInputMode::Rename {
                target_path,
                is_dir,
            },
            text: leaf,
            cursor: sel_end,
            anchor: sel_start,
            error: None,
            workspace_gen,
            select_all_toggle: false,
        }
    }

    /// Creates an inline New File editor anchored beneath `base_dir` (empty string for root).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn for_new_file(base_dir: String, workspace_gen: u64) -> Self {
        Self {
            mode: NameInputMode::Create {
                base_dir,
                is_dir: false,
            },
            text: String::new(),
            cursor: 0,
            anchor: 0,
            error: None,
            workspace_gen,
            select_all_toggle: false,
        }
    }

    /// Returns the active edit mode.
    #[must_use]
    pub(crate) const fn mode(&self) -> &NameInputMode {
        &self.mode
    }

    /// Returns the full editable text.
    #[must_use]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Returns the current ordered selection byte range `(start, end)`.
    #[must_use]
    pub(crate) const fn selection_range(&self) -> (usize, usize) {
        if self.anchor <= self.cursor {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }

    /// Splits the text into `(before, selected, after)` for inline highlight rendering.
    #[must_use]
    pub(crate) fn selection_parts(&self) -> (&str, &str, &str) {
        let (start, end) = self.selection_range();
        let before = self.text.get(..start).unwrap_or("");
        let selected = self.text.get(start..end).unwrap_or("");
        let after = self.text.get(end..).unwrap_or("");
        (before, selected, after)
    }

    /// Returns the currently selected substring.
    #[must_use]
    pub(crate) fn selected_text(&self) -> &str {
        self.selection_parts().1
    }

    /// Returns any inline validation error message shown beside the row.
    #[must_use]
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Replaces the current selection (or inserts at cursor) with sanitized text (supports IME).
    #[cfg(test)]
    pub(crate) fn insert_text(&mut self, input: &str) -> bool {
        let clean: String = input.chars().filter(|ch| !ch.is_control()).collect();
        if clean.is_empty() {
            return false;
        }
        let (start, end) = self.selection_range();
        self.text.replace_range(start..end, &clean);
        self.cursor = start + clean.len();
        self.anchor = self.cursor;
        self.error = None;
        true
    }

    /// Deletes the active selection or the previous UTF-8 scalar value.
    pub(crate) fn delete_backward(&mut self) -> bool {
        let (start, end) = self.selection_range();
        if start != end {
            self.text.replace_range(start..end, "");
            self.cursor = start;
            self.anchor = start;
            self.error = None;
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let prev = prev_char_boundary(&self.text, self.cursor);
        self.text.replace_range(prev..self.cursor, "");
        self.cursor = prev;
        self.anchor = prev;
        self.error = None;
        true
    }

    /// Deletes the active selection or the next UTF-8 scalar value.
    pub(crate) fn delete_forward(&mut self) -> bool {
        let (start, end) = self.selection_range();
        if start != end {
            self.text.replace_range(start..end, "");
            self.cursor = start;
            self.anchor = start;
            self.error = None;
            return true;
        }
        if self.cursor >= self.text.len() {
            return false;
        }
        let next = next_char_boundary(&self.text, self.cursor);
        self.text.replace_range(self.cursor..next, "");
        self.anchor = self.cursor;
        self.error = None;
        true
    }

    /// Moves cursor left by one char, collapsing selection when `extend` is false.
    pub(crate) fn move_left(&mut self, extend: bool) {
        let (start, end) = self.selection_range();
        if !extend && start != end {
            self.cursor = start;
            self.anchor = start;
            return;
        }
        self.cursor = prev_char_boundary(&self.text, self.cursor);
        if !extend {
            self.anchor = self.cursor;
        }
    }

    /// Moves cursor right by one char, collapsing selection when `extend` is false.
    pub(crate) fn move_right(&mut self, extend: bool) {
        let (start, end) = self.selection_range();
        if !extend && start != end {
            self.cursor = end;
            self.anchor = end;
            return;
        }
        self.cursor = next_char_boundary(&self.text, self.cursor);
        if !extend {
            self.anchor = self.cursor;
        }
    }

    /// Moves cursor to byte 0, optionally extending selection.
    pub(crate) fn move_home(&mut self, extend: bool) {
        self.cursor = 0;
        if !extend {
            self.anchor = 0;
        }
    }

    /// Moves cursor to the end of text, optionally extending selection.
    pub(crate) fn move_end(&mut self, extend: bool) {
        self.cursor = self.text.len();
        if !extend {
            self.anchor = self.cursor;
        }
    }

    /// Selects the entire input text (`Ctrl+A`).
    pub(crate) fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    /// Cycles selection between full name and stem on repeated `F2` presses.
    pub(crate) fn cycle_f2_selection(&mut self) {
        let is_dir = matches!(self.mode, NameInputMode::Rename { is_dir: true, .. });
        self.select_all_toggle = !self.select_all_toggle;
        let (start, end) = if self.select_all_toggle {
            (0, self.text.len())
        } else {
            stem_selection_range(&self.text, is_dir)
        };
        self.anchor = start;
        self.cursor = end;
    }

    /// Validates the current draft against workspace rules without touching disk.
    pub(crate) fn validate(&self, workspace_root: &Path) -> Result<NameInputPlan, String> {
        match &self.mode {
            NameInputMode::Rename { target_path, .. } => {
                let plan = plan_rename(workspace_root, target_path, &self.text)
                    .map_err(|error| error.to_string())?;
                // Also run full portable Windows/Unix component checks on the new leaf.
                let leaf = plan
                    .new_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&plan.new_path);
                validate_relative_path(Path::new(leaf)).map_err(|error| error.to_string())?;
                Ok(NameInputPlan::Rename {
                    old_path: plan.old_path,
                    new_path: plan.new_path,
                })
            }
            #[cfg(test)]
            NameInputMode::Create { base_dir, is_dir } => {
                let rel_path = validate_nested_create_path(workspace_root, base_dir, &self.text)?;
                Ok(NameInputPlan::Create {
                    rel_path,
                    is_dir: *is_dir,
                })
            }
        }
    }

    /// Executes the validated rename or nested create operation, storing inline errors on failure.
    pub(crate) fn execute(
        &mut self,
        file_ops: &FileOpLifecycle,
        expected_gen: u64,
    ) -> Result<NameInputOutcome, String> {
        if expected_gen != self.workspace_gen {
            let msg = format!(
                "workspace changed during inline edit (expected gen {}, current {expected_gen})",
                self.workspace_gen
            );
            self.error = Some(msg.clone());
            return Err(msg);
        }
        let plan = match self.validate(file_ops.root()) {
            Ok(plan) => plan,
            Err(msg) => {
                self.error = Some(msg.clone());
                return Err(msg);
            }
        };
        match plan {
            NameInputPlan::Rename { old_path, new_path } => {
                if old_path == new_path {
                    return Ok(NameInputOutcome::NoChange);
                }
                if let Err(err) = file_ops.rename(Path::new(&old_path), Path::new(&new_path)) {
                    let msg = err.to_string();
                    self.error = Some(msg.clone());
                    return Err(msg);
                }
                Ok(NameInputOutcome::Renamed(PathRewrite { old_path, new_path }))
            }
            #[cfg(test)]
            NameInputPlan::Create { rel_path, is_dir } => {
                let abs = file_ops.root().join(&rel_path);
                if let Some(parent) = abs.parent()
                    && !parent.exists()
                    && let Err(err) = std::fs::create_dir_all(parent)
                {
                    let msg = format!("failed to create parent directory: {err}");
                    self.error = Some(msg.clone());
                    return Err(msg);
                }
                let kind = if is_dir {
                    CreateKind::Directory
                } else {
                    CreateKind::File
                };
                if let Err(err) = file_ops.create(Path::new(&rel_path), kind) {
                    let msg = err.to_string();
                    self.error = Some(msg.clone());
                    return Err(msg);
                }
                Ok(NameInputOutcome::Created { rel_path, is_dir })
            }
        }
    }
}

/// Computes the `F2` pre-selection byte range: stem before last `.`, or full name for dotfiles.
#[must_use]
pub(crate) fn stem_selection_range(name: &str, is_dir: bool) -> (usize, usize) {
    if is_dir || name.is_empty() {
        return (0, name.len());
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => (0, dot),
        // Dotfiles like `.gitignore` or `.env` select all rather than stripping the leading dot.
        _ => (0, name.len()),
    }
}

/// Validates a new file/folder entry that may include nested segments like `a/b/c.rs`.
#[cfg(test)]
fn validate_nested_create_path(
    workspace_root: &Path,
    base_dir: &str,
    raw_input: &str,
) -> Result<String, String> {
    let normalized_input = raw_input.trim().replace('\\', "/");
    let trimmed = normalized_input.trim_matches('/');
    if trimmed.is_empty() {
        return Err("name cannot be empty".to_owned());
    }
    if normalized_input.starts_with('/') {
        return Err("absolute paths are not allowed".to_owned());
    }
    let segments: Vec<&str> = trimmed.split('/').collect();
    if segments.iter().any(|seg| seg.is_empty() || *seg == "." || *seg == "..") {
        return Err("invalid path segment".to_owned());
    }
    let joined = if base_dir.trim().is_empty() {
        trimmed.to_owned()
    } else {
        format!("{}/{trimmed}", base_dir.trim_matches('/'))
    };
    validate_relative_path(Path::new(&joined)).map_err(|err| err.to_string())?;
    if std::fs::symlink_metadata(workspace_root.join(&joined)).is_ok() {
        return Err(format!("destination already exists: {joined}"));
    }
    Ok(joined)
}

/// Result of dispatching one virtual-key event to `NameInputState::apply_virtual_key`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameInputKeyAction {
    Ignored,
    Updated,
    CopySelection,
    Confirm,
    Cancel,
}

/// Steps backward to the previous UTF-8 character boundary.
fn prev_char_boundary(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    text.get(..clamped)
        .and_then(|prefix| prefix.char_indices().next_back().map(|(idx, _)| idx))
        .unwrap_or(0)
}

/// Steps forward to the next UTF-8 character boundary.
fn next_char_boundary(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    let Some(rest) = text.get(clamped..) else {
        return text.len();
    };
    rest.chars()
        .next()
        .map_or(text.len(), |ch| clamped + ch.len_utf8())
}

impl NameInputState {
    /// Applies one virtual key chord (Win32 modifier bitmask: `1=Shift`, `2=Ctrl`).
    pub(crate) fn apply_virtual_key(&mut self, vk: u32, modifiers: u16) -> NameInputKeyAction {
        let shift = (modifiers & 1) != 0;
        let ctrl = (modifiers & 2) != 0;
        match vk {
            0x1B => NameInputKeyAction::Cancel,
            0x0D => NameInputKeyAction::Confirm,
            0x41 if ctrl => {
                self.select_all();
                NameInputKeyAction::Updated
            }
            0x43 if ctrl => NameInputKeyAction::CopySelection,
            0x71 => {
                self.cycle_f2_selection();
                NameInputKeyAction::Updated
            }
            0x25 => {
                self.move_left(shift);
                NameInputKeyAction::Updated
            }
            0x27 => {
                self.move_right(shift);
                NameInputKeyAction::Updated
            }
            0x24 => {
                self.move_home(shift);
                NameInputKeyAction::Updated
            }
            0x23 => {
                self.move_end(shift);
                NameInputKeyAction::Updated
            }
            0x08 => {
                let _ = self.delete_backward();
                NameInputKeyAction::Updated
            }
            0x2E => {
                let _ = self.delete_forward();
                NameInputKeyAction::Updated
            }
            _ => NameInputKeyAction::Ignored,
        }
    }
}
