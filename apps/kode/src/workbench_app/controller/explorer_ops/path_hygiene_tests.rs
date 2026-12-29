// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests ensuring Explorer and Tab path copy/reveal actions never leak verbatim prefixes.

use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use kode_core::workspace::FileOpLifecycle;
use kpui::platform::PlatformCommand;
use kpui::prelude::WindowId;

use super::{
    ExplorerMenuAction, ExplorerMenuDispatch, ExplorerOpsController, build_reveal_command,
    resolve_display_abs_path, resolve_display_rel_path,
};

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "kode-w10-path-hygiene-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::create_dir_all(root.join("src"));
        let _ = fs::write(root.join("src/main.rs"), "fn main() {}\n");
        Self { root }
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn test_window() -> WindowId {
    WindowId::new(1, NonZeroU32::MIN)
}

#[test]
fn explorer_copy_path_and_reveal_strip_verbatim_prefixes() {
    let ws = TempWorkspace::new("explorer");
    let canonical = fs::canonicalize(&ws.root).unwrap_or_else(|e| panic!("canonicalize: {e}"));
    let mut ctrl = ExplorerOpsController::new(canonical.clone(), 1);
    let ops = FileOpLifecycle::new(canonical);

    ctrl.state_mut()
        .open_context_menu("src/main.rs", false, 1)
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    let abs_out = ctrl
        .execute_menu_action(&ops, test_window(), ExplorerMenuAction::CopyPath, 1)
        .unwrap_or_else(|e| panic!("copy path: {e}"));
    match abs_out {
        ExplorerMenuDispatch::CopyClipboardText(text) => {
            assert!(!text.starts_with(r"\\?\"), "leaked verbatim prefix: {text}");
            assert!(!text.starts_with("//?/"), "leaked slash verbatim prefix: {text}");
            assert!(text.ends_with("main.rs"), "unexpected path: {text}");
        }
        other => panic!("unexpected dispatch: {other:?}"),
    }

    ctrl.state_mut()
        .open_context_menu("src/main.rs", false, 1)
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    let rel_out = ctrl
        .execute_menu_action(
            &ops,
            test_window(),
            ExplorerMenuAction::CopyRelativePath,
            1,
        )
        .unwrap_or_else(|e| panic!("copy relative: {e}"));
    assert_eq!(
        rel_out,
        ExplorerMenuDispatch::CopyClipboardText("src/main.rs".to_owned())
    );

    ctrl.state_mut()
        .open_context_menu("src/main.rs", false, 1)
        .unwrap_or_else(|e| panic!("open menu: {e}"));
    let prompt_out = ctrl
        .execute_menu_action(&ops, test_window(), ExplorerMenuAction::CopyAsPrompt, 1)
        .unwrap_or_else(|e| panic!("copy prompt: {e}"));
    assert_eq!(
        prompt_out,
        ExplorerMenuDispatch::CopyClipboardText("`src/main.rs`".to_owned())
    );

    let reveal = build_reveal_command(test_window(), Path::new(r"\\?\C:\foo\bar.rs"));
    assert_eq!(
        reveal,
        PlatformCommand::RevealInFileManager {
            window: test_window(),
            path: r"C:\foo\bar.rs".to_owned(),
        }
    );
    let reveal_unc = build_reveal_command(
        test_window(),
        Path::new(r"\\?\UNC\srv\share\bar.rs"),
    );
    assert_eq!(
        reveal_unc,
        PlatformCommand::RevealInFileManager {
            window: test_window(),
            path: r"\\srv\share\bar.rs".to_owned(),
        }
    );
}

#[test]
fn display_path_helpers_handle_canonical_roots_and_unc_targets() {
    assert_eq!(
        resolve_display_abs_path(Path::new(r"\\?\C:\repo"), r"\\?\C:\repo\src\a.rs"),
        r"C:\repo\src\a.rs"
    );
    assert_eq!(
        resolve_display_abs_path(Path::new(r"\\?\C:\repo"), r"\\?\UNC\srv\share\a.rs"),
        r"\\srv\share\a.rs"
    );
    assert_eq!(
        resolve_display_abs_path(Path::new(r"\\?\C:\repo"), "src/a.rs"),
        format!(r"C:\repo{}src/a.rs", std::path::MAIN_SEPARATOR)
    );
    assert_eq!(
        resolve_display_rel_path(Path::new(r"\\?\C:\repo"), r"\\?\C:\repo\src\a.rs"),
        "src/a.rs"
    );
    assert_eq!(
        resolve_display_rel_path(Path::new(r"\\?\C:\repo"), r"C:\repo\src\a.rs"),
        "src/a.rs"
    );
    assert_eq!(
        resolve_display_rel_path(Path::new(r"C:\repo"), r"\\?\C:\repo\src\a.rs"),
        "src/a.rs"
    );
    assert_eq!(
        resolve_display_rel_path(Path::new(r"\\?\C:\repo"), r"\\?\UNC\srv\share\ext.rs"),
        r"\\srv\share\ext.rs"
    );
}
