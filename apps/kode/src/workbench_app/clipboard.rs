// @author kongweiguang
#![deny(unsafe_code)]

//! Explorer file clipboard (Ctrl+C/X/V) and conflict-checked `DnD` via `FileOpLifecycle`.

use std::path::Path;

use kode_core::workspace::{FileOpLifecycle, MoveOutcome, validate_relative_path};

/// Whether queued clipboard entries should be copied or moved on paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardMode {
    Copy,
    Cut,
}

/// Summary returned after pasting or dropping one batch of workspace entries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClipboardBatchOutcome {
    pub(crate) applied: Vec<String>,
    pub(crate) conflicts: Vec<String>,
    pub(crate) warnings: Vec<String>,
}

/// Workspace-scoped Explorer file clipboard routed through safe `FileOpLifecycle` mutations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileClipboard {
    mode: Option<ClipboardMode>,
    sources: Vec<String>,
}

impl FileClipboard {
    /// Records selected workspace-relative paths for a subsequent copy paste.
    pub(crate) fn copy(&mut self, paths: Vec<String>) {
        self.set_entries(ClipboardMode::Copy, paths);
    }

    /// Records selected workspace-relative paths for a subsequent move paste.
    pub(crate) fn cut(&mut self, paths: Vec<String>) {
        self.set_entries(ClipboardMode::Cut, paths);
    }

    /// Clears staged clipboard entries without touching the filesystem.
    pub(crate) fn clear(&mut self) {
        self.mode = None;
        self.sources.clear();
    }

    /// Returns the active clipboard mode, if entries are staged.
    #[cfg(test)]
    pub(crate) const fn mode(&self) -> Option<ClipboardMode> {
        self.mode
    }

    /// Returns staged relative paths.
    #[cfg(test)]
    pub(crate) fn sources(&self) -> &[String] {
        &self.sources
    }

    /// Applies staged Copy or Cut entries into `dest_dir` with conflict and recursion checks.
    ///
    /// Clears staged entries after a Cut batch completes cleanly without conflicts; preserves Copy
    /// entries so users can paste into multiple directories.
    pub(crate) fn paste_into(
        &mut self,
        file_ops: &FileOpLifecycle,
        dest_dir: &str,
    ) -> Result<ClipboardBatchOutcome, String> {
        let Some(mode) = self.mode else {
            return Ok(ClipboardBatchOutcome::default());
        };
        if self.sources.is_empty() {
            return Ok(ClipboardBatchOutcome::default());
        }
        let outcome = execute_transfer(file_ops, mode, &self.sources, dest_dir)?;
        if mode == ClipboardMode::Cut && outcome.conflicts.is_empty() {
            self.clear();
        }
        Ok(outcome)
    }

    /// Handles a drag-and-drop move into `dest_dir` through the exact same safety checks.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "Production drag-drop entry wired by Explorer drop handler")
    )]
    pub(crate) fn drop_move(
        file_ops: &FileOpLifecycle,
        source: &str,
        dest_dir: &str,
    ) -> Result<ClipboardBatchOutcome, String> {
        execute_transfer(
            file_ops,
            ClipboardMode::Cut,
            &[source.to_string()],
            dest_dir,
        )
    }

    /// Stores normalized non-empty relative paths without duplicates.
    fn set_entries(&mut self, mode: ClipboardMode, paths: Vec<String>) {
        let mut normalized = Vec::new();
        for raw in paths {
            let clean = raw.trim().replace('\\', "/");
            if clean.is_empty() || normalized.iter().any(|existing| existing == &clean) {
                continue;
            }
            normalized.push(clean);
        }
        if normalized.is_empty() {
            self.clear();
        } else {
            self.mode = Some(mode);
            self.sources = normalized;
        }
    }
}

/// Executes conflict-checked copy or move transfers via `FileOpLifecycle`.
///
/// Symlinks are transferred without following or recursing into targets; cross-volume fallback
/// surfaces `PartialSourceRetained` as an explicit warning.
fn execute_transfer(
    file_ops: &FileOpLifecycle,
    mode: ClipboardMode,
    sources: &[String],
    dest_dir: &str,
) -> Result<ClipboardBatchOutcome, String> {
    let clean_dest = dest_dir.trim().trim_matches('/').replace('\\', "/");
    if !clean_dest.is_empty() {
        validate_relative_path(Path::new(&clean_dest))
            .map_err(|error| format!("invalid destination directory: {error}"))?;
    }
    let mut outcome = ClipboardBatchOutcome::default();
    for raw_source in sources {
        let source = raw_source.trim().trim_matches('/').replace('\\', "/");
        if source.is_empty() {
            continue;
        }
        validate_relative_path(Path::new(&source))
            .map_err(|error| format!("invalid source path: {error}"))?;
        let file_name = source
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| format!("source path has no leaf name: {source}"))?;
        let target = if clean_dest.is_empty() {
            file_name.to_string()
        } else {
            format!("{clean_dest}/{file_name}")
        };
        if is_self_or_descendant(&source, &target) {
            outcome.conflicts.push(format!(
                "cannot transfer '{source}' into itself or a descendant '{target}'"
            ));
            continue;
        }
        let abs_target = file_ops.root().join(&target);
        if std::fs::symlink_metadata(&abs_target).is_ok() {
            outcome
                .conflicts
                .push(format!("destination already exists: '{target}'"));
            continue;
        }
        match mode {
            ClipboardMode::Copy => {
                file_ops
                    .copy(Path::new(&source), Path::new(&target))
                    .map_err(|error| {
                        format!("copy failed for '{source}' -> '{target}': {error}")
                    })?;
                outcome.applied.push(target);
            }
            ClipboardMode::Cut => {
                let result = file_ops
                    .move_path(Path::new(&source), Path::new(&target))
                    .map_err(|error| {
                        format!("move failed for '{source}' -> '{target}': {error}")
                    })?;
                match result {
                    MoveOutcome::Completed(_) => outcome.applied.push(target),
                    MoveOutcome::PartialSourceRetained(retention) => {
                        outcome.applied.push(target.clone());
                        outcome.warnings.push(format!(
                            "moved '{source}' to '{target}', retained source at '{}'",
                            retention.retained_source_path().display()
                        ));
                    }
                    _ => outcome.applied.push(target),
                }
            }
        }
    }
    Ok(outcome)
}

/// Checks whether `target` equals `source` or lives beneath `source/`.
fn is_self_or_descendant(source: &str, target: &str) -> bool {
    if source == target {
        return true;
    }
    target
        .strip_prefix(source)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("kode-clip-{label}-{}-{id}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
            Self(root)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn copy_and_cut_paste_respect_conflicts_and_recursion_guards() {
        let scratch = Scratch::new("ops");
        let root = &scratch.0;
        fs::create_dir_all(root.join("src/sub")).unwrap_or_else(|e| panic!("{e}"));
        fs::create_dir_all(root.join("dst")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(root.join("src/a.txt"), b"hello").unwrap_or_else(|e| panic!("{e}"));
        fs::write(root.join("dst/existing.txt"), b"keep").unwrap_or_else(|e| panic!("{e}"));
        fs::write(root.join("src/existing.txt"), b"new").unwrap_or_else(|e| panic!("{e}"));
        let ops = FileOpLifecycle::new(root);

        // Copy keeps clipboard active after paste.
        let mut clip = FileClipboard::default();
        clip.copy(vec!["src/a.txt".to_string()]);
        let out = clip
            .paste_into(&ops, "dst")
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(out.applied, vec!["dst/a.txt"]);
        assert!(out.conflicts.is_empty());
        assert_eq!(clip.mode(), Some(ClipboardMode::Copy));
        assert!(root.join("src/a.txt").exists());
        assert_eq!(
            fs::read(root.join("dst/a.txt")).unwrap_or_default(),
            b"hello"
        );

        // Conflict refuses to overwrite existing destination file.
        clip.copy(vec!["src/existing.txt".to_string()]);
        let conflict = clip
            .paste_into(&ops, "dst")
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(conflict.applied.is_empty());
        assert_eq!(conflict.conflicts.len(), 1);
        assert_eq!(
            fs::read(root.join("dst/existing.txt")).unwrap_or_default(),
            b"keep"
        );

        // Recursion guard blocks copying a folder into its own descendant.
        clip.copy(vec!["src".to_string()]);
        let rec = clip
            .paste_into(&ops, "src/sub")
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(rec.applied.is_empty());
        assert_eq!(rec.conflicts.len(), 1);

        // DnD move transfers cleanly and clears source.
        let moved =
            FileClipboard::drop_move(&ops, "src/a.txt", "").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(moved.applied, vec!["a.txt"]);
        assert!(!root.join("src/a.txt").exists());
        assert!(root.join("a.txt").exists());

        // Cut clears clipboard only when no conflicts remain.
        clip.cut(vec!["a.txt".to_string()]);
        let cut = clip
            .paste_into(&ops, "src")
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(cut.applied, vec!["src/a.txt"]);
        assert_eq!(clip.mode(), None);
        assert!(clip.sources().is_empty());
    }
}
