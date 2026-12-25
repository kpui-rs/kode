// @author kongweiguang

//! Internal Explorer Cut/Copy/Paste clipboard with collision checks and safe cross-volume moves.

use std::path::Path;

use kode_core::workspace::{FileOpLifecycle, MoveOutcome};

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

/// Executes conflict-checked Copy or Cut paste operations via `FileOpLifecycle`.
pub(super) fn execute_paste(
    file_ops: &FileOpLifecycle,
    mode: ExplorerClipboardMode,
    sources: &[String],
    clean_dest: &str,
) -> Result<ExplorerPasteOutcome, ExplorerOpError> {
    let mut outcome = ExplorerPasteOutcome::default();
    for source in sources {
        let file_name = source
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| ExplorerOpError::InvalidPath(source.clone()))?;
        let target = if clean_dest.is_empty() {
            file_name.to_string()
        } else {
            format!("{clean_dest}/{file_name}")
        };
        if source == &target
            || target
                .strip_prefix(source.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
        {
            outcome.conflicts.push(format!(
                "cannot transfer '{source}' into itself or descendant '{target}'"
            ));
            continue;
        }
        if std::fs::symlink_metadata(file_ops.root().join(&target)).is_ok() {
            outcome
                .conflicts
                .push(format!("destination already exists: '{target}'"));
            continue;
        }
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
