// @author kongweiguang
#![deny(unsafe_code)]

//! Pure planner mapping OS Explorer file/folder drag-drops into workbench actions.

use std::path::PathBuf;

use kode_core::workspace::MultiRootWorkspace;

/// Deterministic action plan derived from OS Explorer dropped paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DropPlan {
    None,
    OpenWorkspaceFolder(PathBuf),
    OpenWorkspaceManifest(PathBuf),
    OpenFiles(Vec<PathBuf>),
}

/// Classifies dropped filesystem paths without mutating UI state directly.
///
/// Precedence matches VS Code / Winc: `.code-workspace` manifest -> directory -> deduplicated files.
#[allow(
    dead_code,
    reason = "Connected to host WM_DROPFILES delivery during Wave P7-2 integration"
)]
pub(crate) fn plan_external_drop(paths: &[PathBuf]) -> DropPlan {
    if paths.is_empty() {
        return DropPlan::None;
    }
    if let Some(manifest) = paths
        .iter()
        .find(|p| MultiRootWorkspace::is_manifest_path(p) && p.is_file())
    {
        return DropPlan::OpenWorkspaceManifest(manifest.clone());
    }
    if let Some(dir) = paths.iter().find(|p| p.is_dir()) {
        return DropPlan::OpenWorkspaceFolder(dir.clone());
    }
    let mut files = Vec::new();
    for path in paths {
        if path.is_file() && !files.contains(path) {
            files.push(path.clone());
        }
    }
    if files.is_empty() {
        DropPlan::None
    } else {
        DropPlan::OpenFiles(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn plans_manifest_folder_and_deduplicated_file_drops() {
        let dir = std::env::temp_dir().join(format!("kode-p7-drop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sub = dir.join("proj");
        let _ = fs::create_dir_all(&sub);
        let f1 = dir.join("a.rs");
        let f2 = dir.join("b.rs");
        let ws_file = dir.join("demo.code-workspace");
        let _ = fs::write(&f1, "fn a() {}\n");
        let _ = fs::write(&f2, "fn b() {}\n");
        let _ = fs::write(&ws_file, "{\"folders\":[]}\n");

        assert_eq!(plan_external_drop(&[]), DropPlan::None);
        assert_eq!(
            plan_external_drop(&[f1.clone(), f2.clone(), f1.clone()]),
            DropPlan::OpenFiles(vec![f1.clone(), f2])
        );
        assert_eq!(
            plan_external_drop(&[f1.clone(), sub.clone()]),
            DropPlan::OpenWorkspaceFolder(sub.clone())
        );
        assert_eq!(
            plan_external_drop(&[sub, ws_file.clone(), f1]),
            DropPlan::OpenWorkspaceManifest(ws_file)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
