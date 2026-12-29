// @author kongweiguang
#![deny(unsafe_code)]

//! Live CLI launch intent handling (`path[:line[:col]]`, `--diff <a> <b>`, `.code-workspace`).

use std::fs;
use std::path::{Path, PathBuf};

use kode_buffer::DocumentRevision;
use kode_core::RecentWorkspaces;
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

/// Resolves the workspace root directory without consulting a profile's recent history.
#[cfg(test)]
pub(crate) fn resolve_launch_root(
    intent: &LaunchIntent,
    fallback: &Path,
) -> (PathBuf, Option<MultiRootWorkspace>) {
    resolve_launch_root_with_profile(intent, None, fallback)
}

/// Resolves the workspace root directory and optional `.code-workspace` manifest.
///
/// When launched with no explicit file, folder, or `--diff` argument, prefers the most
/// recently opened existing workspace inside `profile_dir/recent-workspaces.json` before
/// falling back to `fallback` so restarts restore the user's previous session even from
/// another working directory.
pub(crate) fn resolve_launch_root_with_profile(
    intent: &LaunchIntent,
    profile_dir: Option<&Path>,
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
        if let Some(dir) = profile_dir
            && let Ok(recent) = RecentWorkspaces::load_from_path(&dir.join("recent-workspaces.json"))
            && let Some(found) = recent
                .entries()
                .iter()
                .map(|entry| PathBuf::from(&entry.path))
                .find(|path| path.is_dir())
        {
            return (found, None);
        }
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
    ///
    /// Returns `Ok(true)` when at least one file tab was opened so callers can persist
    /// the updated session snapshot immediately rather than waiting for `WM_CLOSE`.
    pub(crate) fn apply_launch_intent(&mut self, intent: &LaunchIntent) -> Result<bool, String> {
        if let Some(diff) = &intent.diff {
            self.mark_entry_file_opened();
            self.open_standalone_diff(&diff.left, &diff.right)?;
            return Ok(false);
        }
        let mut opened_any = false;
        for target in &intent.targets {
            if MultiRootWorkspace::is_manifest_path(&target.path)
                && target.path.is_file()
                && let Ok(manifest) = MultiRootWorkspace::load(&target.path)
            {
                self.attach_multi_root(manifest);
                continue;
            }
            if !target.path.is_file() {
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
            opened_any = true;
        }
        if opened_any {
            // Suppress fallback startup entry-file hydration so CLI targets remain active.
            self.mark_entry_file_opened();
        }
        Ok(opened_any)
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
    if let Some(rel) = kode_core::format_relative_display_path(&abs_root, &abs_path)
        && !rel.is_empty()
    {
        return rel;
    }
    kode_core::format_display_path(path)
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
        let opened = wb
            .apply_launch_intent(&file_intent)
            .unwrap_or_else(|e| panic!("file intent failed: {e}"));
        assert!(opened);
        assert_eq!(wb.active_tab().map(|t| t.display_path()), Some("main.rs"));

        let diff_intent = LaunchIntent {
            targets: Vec::new(),
            diff: Some(DiffLaunchSpec { left, right }),
            wait: false,
        };
        let diff_opened = wb
            .apply_launch_intent(&diff_intent)
            .unwrap_or_else(|e| panic!("diff intent failed: {e}"));
        assert!(!diff_opened);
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

    #[test]
    fn no_arg_relaunch_restores_recent_workspace_and_saved_session_without_hydration_override() {
        use crate::workbench_app::messages::chrome_layout::W10State;
        use crate::workbench_app::shell_state::ShellState;

        let base = std::env::temp_dir().join(format!("kode-p72c-sess-{}", std::process::id()));
        let ws = base.join("project");
        let other_cwd = base.join("unrelated-cwd");
        let profile = base.join("profile");
        let sessions = profile.join("sessions");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&ws).unwrap_or_else(|e| panic!("mkdir ws: {e}"));
        fs::create_dir_all(&other_cwd).unwrap_or_else(|e| panic!("mkdir cwd: {e}"));
        fs::create_dir_all(&profile).unwrap_or_else(|e| panic!("mkdir profile: {e}"));
        let sample = ws.join("sample.rs");
        fs::write(&sample, "pub fn answer() -> u32 { 42 }\n")
            .unwrap_or_else(|e| panic!("write sample: {e}"));
        fs::write(ws.join("main.rs"), "fn main() {}\n")
            .unwrap_or_else(|e| panic!("write main: {e}"));

        let launch1 = LaunchIntent {
            targets: vec![PathTarget {
                path: sample,
                line: None,
                col: None,
            }],
            diff: None,
            wait: false,
        };
        let (root1, _) = resolve_launch_root_with_profile(&launch1, Some(&profile), &other_cwd);
        let mut wb1 = KodeWorkbench::new_skeleton(&root1).unwrap_or_else(|e| panic!("{e}"));
        let opened = wb1
            .apply_launch_intent(&launch1)
            .unwrap_or_else(|e| panic!("launch1 intent: {e}"));
        assert!(opened);
        let mut recent = RecentWorkspaces::new();
        recent.record_open(root1.to_string_lossy().into_owned(), 100);
        recent
            .save_to_path(&profile.join("recent-workspaces.json"))
            .unwrap_or_else(|e| panic!("save recent: {e}"));
        wb1.save_session_to_dir(&sessions, &ShellState::default(), &W10State::default())
            .unwrap_or_else(|e| panic!("save session: {e}"));

        // Simulate forced exit followed by a no-arg relaunch from a different working directory.
        let launch2 = LaunchIntent::default();
        let (root2, _) = resolve_launch_root_with_profile(&launch2, Some(&profile), &other_cwd);
        assert_eq!(root2, root1);

        let mut wb2 = KodeWorkbench::new_skeleton(&root2).unwrap_or_else(|e| panic!("{e}"));
        let mut shell2 = ShellState::default();
        let mut w10_2 = W10State::default();
        assert!(wb2.restore_session_from_dir(&sessions, &mut shell2, &mut w10_2));
        assert_eq!(wb2.active_tab().map(|t| t.display_path()), Some("sample.rs"));

        wb2.start_background_hydration();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let _ = wb2.poll_async_services();
            if !wb2.is_startup_hydrating() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            wb2.active_tab().map(|t| t.display_path()),
            Some("sample.rs"),
            "background hydration must not replace restored sample.rs tab"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
