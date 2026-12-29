// @author kongweiguang

//! Keyboard navigation state transitions for the Explorer tree.

use super::{ExplorerController, ExplorerError, ExplorerRow};

/// Logical keyboard actions handled by the Explorer tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExplorerKey {
    /// Moves selection to the previous visible row.
    Up,
    /// Moves selection to the next visible row.
    Down,
    /// Extends multi-selection upward by one visible row (`Shift+Up`).
    ShiftUp,
    /// Extends multi-selection downward by one visible row (`Shift+Down`).
    ShiftDown,
    /// Jumps selection to the first visible row (`Home`).
    Home,
    /// Jumps selection to the last visible row (`End`).
    End,
    /// Selects all visible non-root rows (`Ctrl+A`).
    SelectAll,
    /// Stages selected roots for copy (`Ctrl+C`).
    Copy,
    /// Stages selected roots for cut (`Ctrl+X`).
    Cut,
    /// Pastes staged clipboard entries into the active directory (`Ctrl+V`).
    Paste,
    /// Collapses the selected expanded directory, or jumps to its parent directory.
    Left,
    /// Expands the selected collapsed directory, or enters its first visible child.
    Right,
    /// Toggles the selected directory or opens the selected file.
    Enter,
    /// Toggles the selected directory without opening a file.
    Space,
    /// Initiates inline rename for the selected entry.
    F2,
    /// Requests trash confirmation for the selected entry.
    Delete,
}

/// Action returned to the workbench reducer after applying one Explorer key press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExplorerKeyOutcome {
    /// No visible row changed or the key did not apply to the current selection.
    Noop,
    /// Selection moved to the returned workspace-relative path.
    SelectionChanged(String),
    /// The returned directory path was toggled (expanded or collapsed).
    ToggleExpand(String),
    /// The returned file path should be opened in the editor.
    OpenFile(String),
    /// Inline rename should start for the returned workspace-relative path.
    StartRename(String),
    /// Trash confirmation should open for the returned workspace-relative path.
    RequestTrash(String),
    /// Batch trash confirmation should open for the deduplicated selected roots.
    RequestTrashBatch(Vec<String>),
    /// Selected deduplicated root paths should be copied to the Explorer clipboard.
    CopyPaths(Vec<String>),
    /// Selected deduplicated root paths should be cut to the Explorer clipboard.
    CutPaths(Vec<String>),
    /// Clipboard entries should be pasted into the returned relative target directory.
    PasteInto(String),
}

/// Applies one keyboard navigation event against the current visible row slice.
///
/// Works identically for raw and compacted slices because row actions always target each row's
/// deepest `path`.
pub fn handle_explorer_key(
    controller: &mut ExplorerController,
    rows: &[ExplorerRow],
    key: ExplorerKey,
) -> Result<ExplorerKeyOutcome, ExplorerError> {
    if rows.is_empty() {
        return Ok(ExplorerKeyOutcome::Noop);
    }
    let current_idx = find_selected_index(controller, rows);
    match key {
        ExplorerKey::Up => {
            let next_idx = match current_idx {
                Some(idx) => idx.saturating_sub(1),
                None => 0,
            };
            let target = rows[next_idx].path.clone();
            if current_idx == Some(next_idx) {
                return Ok(ExplorerKeyOutcome::Noop);
            }
            controller.select_path(Some(target.clone()));
            Ok(ExplorerKeyOutcome::SelectionChanged(target))
        }
        ExplorerKey::Down => {
            let next_idx = match current_idx {
                Some(idx) => (idx + 1).min(rows.len() - 1),
                None => 0,
            };
            let target = rows[next_idx].path.clone();
            if current_idx == Some(next_idx) {
                return Ok(ExplorerKeyOutcome::Noop);
            }
            controller.select_path(Some(target.clone()));
            Ok(ExplorerKeyOutcome::SelectionChanged(target))
        }
        ExplorerKey::ShiftUp
        | ExplorerKey::ShiftDown
        | ExplorerKey::Home
        | ExplorerKey::End
        | ExplorerKey::SelectAll
        | ExplorerKey::Copy
        | ExplorerKey::Cut
        | ExplorerKey::Paste => {
            Ok(handle_multi_and_clipboard(controller, rows, current_idx, key))
        }
        ExplorerKey::Right => handle_right(controller, rows, current_idx),
        ExplorerKey::Left => handle_left(controller, rows, current_idx),
        ExplorerKey::Enter => handle_enter(controller, rows, current_idx),
        ExplorerKey::Space => {
            if current_idx.is_some_and(|idx| rows[idx].has_children) {
                handle_enter(controller, rows, current_idx)
            } else {
                Ok(ExplorerKeyOutcome::Noop)
            }
        },
        ExplorerKey::F2 => Ok(match current_idx {
            Some(idx) if !rows[idx].path.is_empty() => {
                ExplorerKeyOutcome::StartRename(rows[idx].path.clone())
            }
            _ => ExplorerKeyOutcome::Noop,
        }),
        ExplorerKey::Delete => {
            let roots = controller.selection_roots();
            if roots.len() > 1 {
                return Ok(ExplorerKeyOutcome::RequestTrashBatch(roots));
            }
            Ok(match current_idx {
                Some(idx) if !rows[idx].path.is_empty() => {
                    ExplorerKeyOutcome::RequestTrash(rows[idx].path.clone())
                }
                _ => ExplorerKeyOutcome::Noop,
            })
        }
    }
}

/// Handles multi-select range movement, `Ctrl+A`, and `Ctrl+C/X/V` keyboard actions.
fn handle_multi_and_clipboard(
    controller: &mut ExplorerController,
    rows: &[ExplorerRow],
    current_idx: Option<usize>,
    key: ExplorerKey,
) -> ExplorerKeyOutcome {
    match key {
        ExplorerKey::ShiftUp => controller
            .extend_selection_step(rows, -1)
            .map_or(ExplorerKeyOutcome::Noop, ExplorerKeyOutcome::SelectionChanged),
        ExplorerKey::ShiftDown => controller
            .extend_selection_step(rows, 1)
            .map_or(ExplorerKeyOutcome::Noop, ExplorerKeyOutcome::SelectionChanged),
        ExplorerKey::Home => {
            if current_idx == Some(0) && controller.selected_paths().len() <= 1 {
                return ExplorerKeyOutcome::Noop;
            }
            let target = rows[0].path.clone();
            controller.select_path(Some(target.clone()));
            ExplorerKeyOutcome::SelectionChanged(target)
        }
        ExplorerKey::End => {
            let last_idx = rows.len() - 1;
            if current_idx == Some(last_idx) && controller.selected_paths().len() <= 1 {
                return ExplorerKeyOutcome::Noop;
            }
            let target = rows[last_idx].path.clone();
            controller.select_path(Some(target.clone()));
            ExplorerKeyOutcome::SelectionChanged(target)
        }
        ExplorerKey::SelectAll => {
            controller.select_all_visible(rows);
            controller
                .selected_path()
                .map_or(ExplorerKeyOutcome::Noop, |p| {
                    ExplorerKeyOutcome::SelectionChanged(p.to_owned())
                })
        }
        ExplorerKey::Copy => {
            let roots = controller.selection_roots();
            if roots.is_empty() {
                ExplorerKeyOutcome::Noop
            } else {
                ExplorerKeyOutcome::CopyPaths(roots)
            }
        }
        ExplorerKey::Cut => {
            let roots = controller.selection_roots();
            if roots.is_empty() {
                ExplorerKeyOutcome::Noop
            } else {
                ExplorerKeyOutcome::CutPaths(roots)
            }
        }
        ExplorerKey::Paste => {
            let dest = current_idx.map_or_else(String::new, |idx| {
                let row = &rows[idx];
                if row.has_children {
                    row.path.clone()
                } else {
                    row.path
                        .rsplit_once('/')
                        .map_or_else(String::new, |(parent, _)| parent.to_owned())
                }
            });
            ExplorerKeyOutcome::PasteInto(dest)
        }
        _ => ExplorerKeyOutcome::Noop,
    }
}

/// Finds the currently selected index from controller state or row metadata.
fn find_selected_index(controller: &ExplorerController, rows: &[ExplorerRow]) -> Option<usize> {
    if let Some(selected) = controller.selected_path()
        && let Some(idx) = rows.iter().position(|row| row.path == selected)
    {
        return Some(idx);
    }
    rows.iter().position(|row| row.selected)
}

/// Expands a collapsed folder, or moves into the first visible child of an expanded folder.
fn handle_right(
    controller: &mut ExplorerController,
    rows: &[ExplorerRow],
    current_idx: Option<usize>,
) -> Result<ExplorerKeyOutcome, ExplorerError> {
    let Some(idx) = current_idx else {
        return Ok(ExplorerKeyOutcome::Noop);
    };
    let row = &rows[idx];
    if !row.has_children {
        return Ok(ExplorerKeyOutcome::Noop);
    }
    if !row.expanded {
        controller.toggle_directory(&row.path)?;
        return Ok(ExplorerKeyOutcome::ToggleExpand(row.path.clone()));
    }
    if let Some(next) = rows.get(idx + 1)
        && next.depth > row.depth
    {
        let child_path = next.path.clone();
        controller.select_path(Some(child_path.clone()));
        return Ok(ExplorerKeyOutcome::SelectionChanged(child_path));
    }
    Ok(ExplorerKeyOutcome::Noop)
}

/// Collapses an expanded folder, or moves selection to the nearest ancestor row.
fn handle_left(
    controller: &mut ExplorerController,
    rows: &[ExplorerRow],
    current_idx: Option<usize>,
) -> Result<ExplorerKeyOutcome, ExplorerError> {
    let Some(idx) = current_idx else {
        return Ok(ExplorerKeyOutcome::Noop);
    };
    let row = &rows[idx];
    if row.has_children && row.expanded && !row.path.is_empty() {
        controller.toggle_directory(&row.path)?;
        return Ok(ExplorerKeyOutcome::ToggleExpand(row.path.clone()));
    }
    let parent_idx = rows[..idx].iter().rposition(|cand| cand.depth < row.depth);
    if let Some(p_idx) = parent_idx {
        let parent_path = rows[p_idx].path.clone();
        controller.select_path(Some(parent_path.clone()));
        return Ok(ExplorerKeyOutcome::SelectionChanged(parent_path));
    }
    Ok(ExplorerKeyOutcome::Noop)
}

/// Opens a file row or toggles a directory row.
fn handle_enter(
    controller: &mut ExplorerController,
    rows: &[ExplorerRow],
    current_idx: Option<usize>,
) -> Result<ExplorerKeyOutcome, ExplorerError> {
    let Some(idx) = current_idx else {
        return Ok(ExplorerKeyOutcome::Noop);
    };
    let row = &rows[idx];
    if row.has_children {
        if row.path.is_empty() {
            return Ok(ExplorerKeyOutcome::Noop);
        }
        controller.toggle_directory(&row.path)?;
        Ok(ExplorerKeyOutcome::ToggleExpand(row.path.clone()))
    } else {
        Ok(ExplorerKeyOutcome::OpenFile(row.path.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kode_core::workspace::{FsEntry, WorkspaceFs, WorkspaceTree};
    use std::io;
    use std::sync::Arc;

    #[derive(Debug)]
    struct NavFs;

    impl WorkspaceFs for NavFs {
        fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
            match relative_dir {
                "" => Ok(vec![
                    FsEntry::new("src", true, 0),
                    FsEntry::new("README.md", false, 5),
                ]),
                "src" => Ok(vec![FsEntry::new("lib.rs", false, 12)]),
                _ => Ok(Vec::new()),
            }
        }

        fn read_file(&self, _relative_path: &str) -> io::Result<Vec<u8>> {
            Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
        }
    }

    fn mount_expanded() -> ExplorerController {
        let mut ws = WorkspaceTree::new("repo", Arc::new(NavFs))
            .unwrap_or_else(|error| panic!("workspace failed: {error}"));
        ws.expand_dir("")
            .unwrap_or_else(|error| panic!("root expand failed: {error}"));
        ws.expand_dir("src")
            .unwrap_or_else(|error| panic!("src expand failed: {error}"));
        ExplorerController::mount(ws).unwrap_or_else(|error| panic!("mount failed: {error}"))
    }

    #[test]
    fn keyboard_nav_moves_expands_collapses_renames_and_trashes() {
        let mut ctrl = mount_expanded();

        // Empty slice safely returns Noop.
        assert_eq!(
            handle_explorer_key(&mut ctrl, &[], ExplorerKey::Down)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::Noop
        );

        let rows = ctrl.snapshot().rows;
        // First Down selects root (index 0).
        assert_eq!(
            handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Down)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::SelectionChanged(String::new())
        );
        // Root refuses F2 rename and Delete trash.
        assert_eq!(
            handle_explorer_key(&mut ctrl, &rows, ExplorerKey::F2)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::Noop
        );
        assert_eq!(
            handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Delete)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::Noop
        );

        // Down moves to `src`.
        let out = handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Down)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(out, ExplorerKeyOutcome::SelectionChanged("src".to_string()));

        // Right on expanded `src` moves into first child `src/lib.rs`.
        let out = handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Right)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            out,
            ExplorerKeyOutcome::SelectionChanged("src/lib.rs".to_string())
        );

        // Enter on file emits OpenFile; F2 emits StartRename; Delete emits RequestTrash.
        assert_eq!(
            handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Enter)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::OpenFile("src/lib.rs".to_string())
        );
        assert_eq!(
            handle_explorer_key(&mut ctrl, &rows, ExplorerKey::F2)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::StartRename("src/lib.rs".to_string())
        );
        assert_eq!(
            handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Delete)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::RequestTrash("src/lib.rs".to_string())
        );

        // Left on file selects parent `src`.
        assert_eq!(
            handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Left)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::SelectionChanged("src".to_string())
        );

        // Left on expanded `src` collapses it.
        assert_eq!(
            handle_explorer_key(&mut ctrl, &rows, ExplorerKey::Left)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::ToggleExpand("src".to_string())
        );
        let collapsed_rows = ctrl.snapshot().rows;
        assert!(collapsed_rows.iter().all(|r| r.path != "src/lib.rs"));

        // Right on collapsed `src` expands it again.
        assert_eq!(
            handle_explorer_key(&mut ctrl, &collapsed_rows, ExplorerKey::Right)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::ToggleExpand("src".to_string())
        );
        let reopened_rows = ctrl.snapshot().rows;
        assert!(reopened_rows.iter().any(|r| r.path == "src/lib.rs"));

        // Up from `src` returns to root.
        assert_eq!(
            handle_explorer_key(&mut ctrl, &reopened_rows, ExplorerKey::Up)
                .unwrap_or_else(|error| panic!("{error}")),
            ExplorerKeyOutcome::SelectionChanged(String::new())
        );
    }
}
