// @author kongweiguang
#![deny(unsafe_code)]

//! Live CLI launch intent handling (`path[:line[:col]]`, `--diff <a> <b>`, `.code-workspace`).

use std::fs;
use std::path::{Path, PathBuf};

use kode_buffer::DocumentRevision;
use kode_core::workspace::MultiRootWorkspace;
use kode_git::{DiffCompareMode, DiffDocument, RepositoryRevision};

use super::KodeWorkbench;
use crate::cli::{DiffLaunchSpec, PathTarget};

/// Concrete startup launch actions parsed from command-line arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LaunchIntent {
    pub(crate) targets: Vec<PathTarget>,
    pub(crate) diff: Option<DiffLaunchSpec>,
    pub(crate) wait: bool,
}

/// Resolves the workspace root directory and optional multi-root `.code-workspace` manifest.
pub(crate) fn resolve_launch_root(
    intent: &LaunchIntent,
    fallback: &Path,
) -> (PathBuf, Option<MultiRootWorkspace>) {
    if let Some(diff) = &intent.diff {
        let root = diff
            .left
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| fallback.to_path_buf(), Path::to_path_buf);
        return (root, None);
    }
    let Some(first) = intent.targets.first() else {
        return (fallback.to_path_buf(), None);
    };
    let p = &first.path;
    if MultiRootWorkspace::is_manifest_path(p)
        && p.is_file()
        && let Ok(manifest) = MultiRootWorkspace::load(p)
    {
        let root = manifest
            .folders
            .first()
            .filter(|f| f.resolved_path.is_dir())
            .map(|f| f.resolved_path.clone())
            .or_else(|| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| fallback.to_path_buf());
        return (root, Some(manifest));
    }
    if p.is_dir() {
        return (p.clone(), None);
    }
    if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        // Walk upward to anchor at repo root when opening a single file inside a Git repo.
        for anc in parent.ancestors() {
            if anc.join(".git").exists() {
                return (anc.to_path_buf(), None);
            }
        }
        return (parent.to_path_buf(), None);
    }
    (fallback.to_path_buf(), None)
}

impl KodeWorkbench {
    /// Applies CLI file targets (`path[:line[:col]]`) and standalone `--diff <a> <b>`.
    pub(crate) fn apply_launch_intent(&mut self, intent: &LaunchIntent) -> Result<(), String> {
        if let Some(diff) = &intent.diff {
            return self.open_standalone_diff(&diff.left, &diff.right);
        }
        for target in &intent.targets {
            if !target.path.is_file() || MultiRootWorkspace::is_manifest_path(&target.path) {
                continue;
            }
            let rel = relative_or_absolute_label(&self.root, &target.path);
            let line = target.line.unwrap_or(1);
            let col = target.col.unwrap_or(1);
            if line > 1 || col > 1 {
                let _ = self.open_file_at(&rel, line, col)?;
            } else {
                let _ = self.open_file(&rel)?;
            }
        }
        Ok(())
    }

    /// Computes and displays a read-only side-by-side `DiffDocument` for two arbitrary files.
    pub(crate) fn open_standalone_diff(&mut self, left: &Path, right: &Path) -> Result<(), String> {
        let old_text = fs::read_to_string(left)
            .map_err(|e| format!("failed to read left diff file '{}': {e}", left.display()))?;
        let new_text = fs::read_to_string(right)
            .map_err(|e| format!("failed to read right diff file '{}': {e}", right.display()))?;
        let left_name = left
            .file_name()
            .map_or("left", |n| n.to_str().unwrap_or("left"))
            .to_owned();
        let right_name = right
            .file_name()
            .map_or("right", |n| n.to_str().unwrap_or("right"))
            .to_owned();
        let label = format!("{left_name} ↔ {right_name}");
        let doc = DiffDocument::compute(
            1,
            label,
            DiffCompareMode::HeadVsWorktree,
            &old_text,
            &new_text,
            RepositoryRevision::new(1),
            DocumentRevision::new(1),
        )
        .map_err(|e| format!("failed to compute diff: {e}"))?;
        self.git_log
            .set_standalone_diff_doc_with_sides(doc, left_name, right_name);
        Ok(())
    }
}

fn relative_or_absolute_label(root: &Path, path: &Path) -> String {
    let abs_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let abs_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(rel) = abs_path.strip_prefix(&abs_root) {
        return rel.to_string_lossy().replace('\\', "/");
    }
    path.to_string_lossy().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_intent_opens_file_at_line_col_and_standalone_diff_without_git() {
        let dir = std::env::temp_dir().join(format!("kode-p72b-cli-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(dir.join("src"));
        let file = dir.join("src/main.rs");
        let _ = fs::write(&file, "line1\nline2\nline3\nfn target() {}\n");
        let left = dir.join("old.txt");
        let right = dir.join("new.txt");
        let _ = fs::write(&left, "alpha\nbeta\n");
        let _ = fs::write(&right, "alpha\ngamma\n");
        let ws_file = dir.join("demo.code-workspace");
        let _ = fs::write(&ws_file, "{\"folders\":[{\"path\":\"src\",\"name\":\"Src\"}]}\n");

        let ws_intent = LaunchIntent {
            targets: vec![PathTarget {
                path: ws_file,
                line: None,
                col: None,
            }],
            diff: None,
            wait: false,
        };
        let (ws_root, manifest) = resolve_launch_root(&ws_intent, &dir);
        assert!(ws_root.ends_with("src"));
        assert_eq!(manifest.map(|m| m.folders.len()), Some(1));

        let file_intent = LaunchIntent {
            targets: vec![PathTarget {
                path: file,
                line: Some(4),
                col: Some(4),
            }],
            diff: None,
            wait: false,
        };
        let (root, _) = resolve_launch_root(&file_intent, &dir);
        let mut wb = KodeWorkbench::new_skeleton(&root).unwrap_or_else(|e| panic!("{e}"));
        wb.apply_launch_intent(&file_intent)
            .unwrap_or_else(|e| panic!("file intent failed: {e}"));
        assert_eq!(wb.active_tab().map(|t| t.display_path()), Some("main.rs"));

        let diff_intent = LaunchIntent {
            targets: Vec::new(),
            diff: Some(DiffLaunchSpec { left, right }),
            wait: false,
        };
        wb.apply_launch_intent(&diff_intent)
            .unwrap_or_else(|e| panic!("diff intent failed: {e}"));
        assert!(wb.git_log.is_diff_active());
        let proj = wb
            .git_log
            .diff_projection()
            .unwrap_or_else(|| panic!("expected diff projection"));
        assert_eq!(proj.left_header, "old.txt");
        assert_eq!(proj.right_header, "new.txt");
        assert_eq!(proj.left_badge, "old.txt");
        assert_eq!(proj.right_badge, "new.txt");
        let _ = fs::remove_dir_all(&dir);
    }
}
