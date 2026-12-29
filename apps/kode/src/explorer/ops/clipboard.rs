// @author kongweiguang

//! Internal Explorer Cut/Copy/Paste clipboard with collision checks and safe cross-volume moves.

use std::path::Path;

use kode_core::workspace::{FileOpLifecycle, MoveOutcome};

use super::selection_roots::{is_same_or_descendant, next_copy_destination, selection_roots};
use super::{ExplorerOpError, normalize_non_root_rel};

/// Open-document path rewrite emitted after a rename or move succeeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathRewrite {
    pub(crate) old_path: String,
    pub(crate) new_path: String,
}

/// Mode of the Explorer internal file clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExplorerClipboardMode {
    Cut,
    Copy,
}

/// Summary returned after pasting Explorer clipboard entries into a destination directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExplorerPasteOutcome {
    pub(crate) applied: Vec<String>,
    pub(crate) rewrites: Vec<PathRewrite>,
    pub(crate) conflicts: Vec<String>,
    pub(crate) warnings: Vec<String>,
}

/// Internal Explorer clipboard holding normalized relative paths for Cut/Copy/Paste.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExplorerClipboard {
    mode: Option<ExplorerClipboardMode>,
    sources: Vec<String>,
    workspace_gen: u64,
}

impl ExplorerClipboard {
    /// Returns the active clipboard mode when entries are staged for `current_gen`.
    #[must_use]
    pub(crate) const fn mode(&self, current_gen: u64) -> Option<ExplorerClipboardMode> {
        if self.workspace_gen == current_gen {
            self.mode
        } else {
            None
        }
    }

    /// Returns staged paths only when they belong to `current_gen`.
    #[must_use]
    pub(crate) fn sources(&self, current_gen: u64) -> &[String] {
        if self.workspace_gen == current_gen {
            &self.sources
        } else {
            &[]
        }
    }

    /// Stages normalized relative paths for Cut or Copy under `workspace_gen`.
    pub(crate) fn stage(
        &mut self,
        mode: ExplorerClipboardMode,
        paths: Vec<String>,
        workspace_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        let mut clean = Vec::new();
        for raw in paths {
            let normalized = normalize_non_root_rel(&raw)?;
            if !clean.iter().any(|existing| existing == &normalized) {
                clean.push(normalized);
            }
        }
        if clean.is_empty() {
            self.clear();
        } else {
            self.mode = Some(mode);
            self.sources = clean;
            self.workspace_gen = workspace_gen;
        }
        Ok(())
    }

    /// Clears staged clipboard entries.
    pub(crate) fn clear(&mut self) {
        self.mode = None;
        self.sources.clear();
    }
}

/// Executes Copy (auto-suffix on collision) or Cut (collision-guarded move) via `FileOpLifecycle`.
pub(super) fn execute_paste(
    file_ops: &FileOpLifecycle,
    mode: ExplorerClipboardMode,
    sources: &[String],
    clean_dest: &str,
) -> Result<ExplorerPasteOutcome, ExplorerOpError> {
    let mut outcome = ExplorerPasteOutcome::default();
    let roots = selection_roots(sources);
    for source in &roots {
        let file_name = source
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| ExplorerOpError::InvalidPath(source.clone()))?;
        let target = match mode {
            ExplorerClipboardMode::Copy => {
                if source != clean_dest && is_same_or_descendant(source, clean_dest) {
                    outcome.conflicts.push(format!(
                        "cannot copy '{source}' into its own descendant '{clean_dest}'"
                    ));
                    continue;
                }
                next_copy_destination(file_ops.root(), clean_dest, file_name)
            }
            ExplorerClipboardMode::Cut => {
                let direct = if clean_dest.is_empty() {
                    file_name.to_string()
                } else {
                    format!("{clean_dest}/{file_name}")
                };
                if source == &direct || is_same_or_descendant(source, &direct) {
                    outcome.conflicts.push(format!(
                        "cannot transfer '{source}' into itself or descendant '{direct}'"
                    ));
                    continue;
                }
                if std::fs::symlink_metadata(file_ops.root().join(&direct)).is_ok() {
                    outcome
                        .conflicts
                        .push(format!("destination already exists: '{direct}'"));
                    continue;
                }
                direct
            }
        };
        apply_single_transfer(file_ops, mode, source, target, &mut outcome)?;
    }
    Ok(outcome)
}

/// Performs one copy or move transfer and records open-document rewrite hooks on moves.
fn apply_single_transfer(
    file_ops: &FileOpLifecycle,
    mode: ExplorerClipboardMode,
    source: &str,
    target: String,
    outcome: &mut ExplorerPasteOutcome,
) -> Result<(), ExplorerOpError> {
    match mode {
        ExplorerClipboardMode::Copy => {
            file_ops.copy(Path::new(source), Path::new(&target))?;
            outcome.applied.push(target);
        }
        ExplorerClipboardMode::Cut => {
            match file_ops.move_path(Path::new(source), Path::new(&target))? {
                MoveOutcome::PartialSourceRetained(retention) => {
                    outcome.rewrites.push(PathRewrite {
                        old_path: source.to_string(),
                        new_path: target.clone(),
                    });
                    outcome.applied.push(target.clone());
                    outcome.warnings.push(format!(
                        "moved '{source}' to '{target}', retained source at '{}'",
                        retention.retained_source_path().display()
                    ));
                }
                _ => {
                    outcome.rewrites.push(PathRewrite {
                        old_path: source.to_string(),
                        new_path: target.clone(),
                    });
                    outcome.applied.push(target);
                }
            }
        }
    }
    Ok(())
}
