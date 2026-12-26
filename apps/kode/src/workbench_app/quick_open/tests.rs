// @author kongweiguang
#![deny(unsafe_code)]

//! Comprehensive unit tests for Quick Open state, fuzzy matching, symbols, and index fencing.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kode_core::WorkspaceFileIndex;

use super::commands_catalog::{QuickOpenAction, filter_commands, resolved_commands};
use super::fuzzy_text::fuzzy_match_text;
use super::index_worker::{FileIndexCoordinator, IndexWorkerState, scan_workspace_index};
use super::symbols::{SymbolKind, extract_symbols, filter_symbols};
use super::{
    DEFAULT_MAX_VISIBLE_ROWS, GoToLineError, QuickOpenAccept, QuickOpenMode, QuickOpenState,
    parse_go_to_line, split_relative_dir_and_name,
};
use crate::workbench_app::messages::Command;

fn temp_test_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kode_w8_quickopen_{label}_{}_{nanos}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn mode_switches_strictly_from_query_prefix() {
    assert_eq!(QuickOpenMode::from_query(""), QuickOpenMode::Files);
    assert_eq!(QuickOpenMode::from_query("main.rs"), QuickOpenMode::Files);
    assert_eq!(QuickOpenMode::from_query(":"), QuickOpenMode::GoToLine);
    assert_eq!(QuickOpenMode::from_query(":42:5"), QuickOpenMode::GoToLine);
    assert_eq!(QuickOpenMode::from_query(">"), QuickOpenMode::Commands);
    assert_eq!(QuickOpenMode::from_query(">保存"), QuickOpenMode::Commands);
    assert_eq!(QuickOpenMode::from_query("@"), QuickOpenMode::Symbols);
    assert_eq!(QuickOpenMode::from_query("@render"), QuickOpenMode::Symbols);

    assert_eq!(QuickOpenMode::strip_prefix(":42:5"), "42:5");
    assert_eq!(QuickOpenMode::strip_prefix(">保存"), "保存");
    assert_eq!(QuickOpenMode::strip_prefix("@foo"), "foo");
    assert_eq!(QuickOpenMode::strip_prefix("src/a.rs"), "src/a.rs");
}

#[test]
fn file_search_highlights_and_directory_subtitle_split() {
    let index = Arc::new(WorkspaceFileIndex::from_paths(
        vec![
            "apps/kode/src/main.rs".to_owned(),
            "crates/kode_core/src/file_index.rs".to_owned(),
            "README.md".to_owned(),
        ],
        1,
    ));
    let mut state = QuickOpenState::new();
    state.set_workspace_gen(1);
    assert!(state.apply_index_snapshot(index));
    state.open_with_mode(QuickOpenMode::Files);
    state.set_query("fi".to_owned());

    let top = &state.items[0];
    assert_eq!(top.title, "file_index.rs");
    assert_eq!(top.subtitle, "crates/kode_core/src");
    assert!(!top.match_positions.is_empty());
    for &offset in &top.match_positions {
        assert!(top.title.is_char_boundary(offset));
    }

    assert_eq!(split_relative_dir_and_name("README.md"), ("", "README.md"));
    assert_eq!(split_relative_dir_and_name("a/b/c.rs"), ("a/b", "c.rs"));
}

#[test]
fn go_to_line_parses_clamps_and_rejects_invalid_inputs() {
    assert_eq!(parse_go_to_line("", 100, |_| 40), Err(GoToLineError::Empty));
    assert_eq!(
        parse_go_to_line("abc", 100, |_| 40),
        Err(GoToLineError::InvalidSyntax)
    );
    assert_eq!(
        parse_go_to_line("12:abc", 100, |_| 40),
        Err(GoToLineError::InvalidSyntax)
    );
    assert_eq!(
        parse_go_to_line("1:2:3", 100, |_| 40),
        Err(GoToLineError::InvalidSyntax)
    );
    assert_eq!(
        parse_go_to_line("-5", 100, |_| 40),
        Err(GoToLineError::InvalidSyntax)
    );

    let exact = parse_go_to_line("42:5", 100, |_| 40).ok();
    assert!(exact.is_some());
    if let Some(preview) = exact {
        assert_eq!(preview.line, 42);
        assert_eq!(preview.col, 5);
        assert!(!preview.clamped);
        assert_eq!(
            preview.message,
            crate::workbench_app::i18n::tr_args(
                "cmd-qo-goto-preview",
                &[
                    ("line", kode_core::i18n::ArgValue::Int(42)),
                    ("col", kode_core::i18n::ArgValue::Int(5)),
                ],
            )
        );
    }

    let clamped = parse_go_to_line("999:999", 120, |_| 10).ok();
    assert!(clamped.is_some());
    if let Some(preview) = clamped {
        assert_eq!(preview.line, 120);
        assert_eq!(preview.col, 11);
        assert!(preview.clamped);
    }

    let zero_clamped = parse_go_to_line("0:0", 50, |_| 20).ok();
    assert!(zero_clamped.is_some());
    if let Some(preview) = zero_clamped {
        assert_eq!(preview.line, 1);
        assert_eq!(preview.col, 1);
        assert!(preview.clamped);
    }
}

#[test]
fn command_palette_filters_chinese_titles_and_maps_actions() {
    let commands = resolved_commands();
    assert!(commands.iter().any(|c| c.shortcut == "Ctrl+Shift+F"));
    assert!(commands.iter().any(|c| c.shortcut == "Ctrl+R"));
    assert!(commands.iter().any(|c| c.shortcut == "Ctrl+Shift+N"));
    assert!(commands.iter().any(|c| c.shortcut == "Ctrl+F12"));
    assert!(commands.iter().any(|c| c.shortcut == "Ctrl+Alt+S"));
    assert!(commands.iter().any(|c| c.shortcut == "Ctrl+B"));

    let save_query = crate::workbench_app::i18n::tr("cmd-file-save-active");
    let save_matches = filter_commands(&save_query, 10);
    assert!(!save_matches.is_empty());
    assert_eq!(save_matches[0].command.id, "file.save");
    assert_eq!(
        save_matches[0].command.action.to_command(),
        Some(Command::SaveActive)
    );
    for &pos in &save_matches[0].match_positions {
        assert!(save_matches[0].title.is_char_boundary(pos));
    }

    let fuzz = fuzzy_match_text("打开 Git Log", "gitlog");
    assert!(fuzz.is_some());
    if let Some((_, positions)) = fuzz {
        assert_eq!(positions.len(), 6);
        for pos in positions {
            assert!("打开 Git Log".is_char_boundary(pos));
        }
    }
    let git_matches = filter_commands("gitlog", 5);
    assert!(
        git_matches.iter().any(|m| m.command.id == "git.log"),
        "expected gitlog keyword query to match git.log command"
    );

    let goto_query = crate::workbench_app::i18n::tr("cmd-quickopen-goto-line");
    let switch = filter_commands(&goto_query, 5);
    assert_eq!(
        switch[0].command.action,
        QuickOpenAction::SwitchMode(QuickOpenMode::GoToLine)
    );
    assert_eq!(switch[0].command.action.to_command(), None);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single multi-language symbol fixture matrix"
)]
fn outline_extracts_rust_ts_python_java_go_cpp_and_markdown_symbols() {
    let rs = r#"
pub struct Widget {}
pub enum State { Idle }
pub trait Render {
    fn paint(&self);
}
impl<T> Render for Widget {}
pub(crate) mod inner;
pub const LIMIT: usize = 10;
pub type Alias = u32;
pub async fn run_app() {}
"#;
    let rs_syms = extract_symbols("src/lib.rs", rs);
    assert!(
        rs_syms
            .iter()
            .any(|s| s.kind == SymbolKind::Struct && s.name == "Widget")
    );
    assert!(
        rs_syms
            .iter()
            .any(|s| s.kind == SymbolKind::Enum && s.name == "State")
    );
    assert!(
        rs_syms
            .iter()
            .any(|s| s.kind == SymbolKind::Trait && s.name == "Render")
    );
    assert!(
        rs_syms
            .iter()
            .any(|s| s.kind == SymbolKind::Impl && s.name == "Render")
    );
    assert!(
        rs_syms
            .iter()
            .any(|s| s.kind == SymbolKind::Module && s.name == "inner")
    );
    assert!(
        rs_syms
            .iter()
            .any(|s| s.kind == SymbolKind::Const && s.name == "LIMIT")
    );
    assert!(
        rs_syms
            .iter()
            .any(|s| s.kind == SymbolKind::Type && s.name == "Alias")
    );
    let run_fn = rs_syms.iter().find(|s| s.name == "run_app");
    assert!(run_fn.is_some());
    if let Some(sym) = run_fn {
        assert_eq!(sym.line, 11);
        assert_eq!(
            &rs[sym.byte_offset..sym.byte_offset + sym.name.len()],
            "run_app"
        );
    }

    let ts = "export interface Props {}\nexport class Panel {}\nexport type Id = string;\nexport const VERSION = 1;\nexport async function loadData() {}\n";
    let ts_syms = extract_symbols("web/app.ts", ts);
    assert_eq!(ts_syms.len(), 5);
    assert!(
        ts_syms
            .iter()
            .any(|s| s.name == "Props" && s.kind == SymbolKind::Interface)
    );
    assert!(
        ts_syms
            .iter()
            .any(|s| s.name == "VERSION" && s.kind == SymbolKind::Const)
    );

    let py = "class Engine:\n    async def start(self):\n        pass\ndef main():\n    pass\n";
    let py_syms = extract_symbols("app.py", py);
    assert!(
        py_syms
            .iter()
            .any(|s| s.name == "Engine" && s.kind == SymbolKind::Class)
    );
    assert!(
        py_syms
            .iter()
            .any(|s| s.name == "start" && s.kind == SymbolKind::Method)
    );
    assert!(
        py_syms
            .iter()
            .any(|s| s.name == "main" && s.kind == SymbolKind::Function)
    );

    let java = "public class App {}\npublic interface Service {}\npublic enum Role { Admin }\n";
    let java_syms = extract_symbols("App.java", java);
    assert_eq!(java_syms.len(), 3);

    let kt = "sealed class Msg\nsuspend fun fetch() {}\n";
    let kt_syms = extract_symbols("Msg.kt", kt);
    assert_eq!(kt_syms.len(), 2);

    let go = "type Server struct {}\nfunc (s *Server) Start() {}\nfunc main() {}\n";
    let go_syms = extract_symbols("main.go", go);
    assert_eq!(go_syms.len(), 3);
    assert!(
        go_syms
            .iter()
            .any(|s| s.name == "Start" && s.kind == SymbolKind::Method)
    );

    let cpp = "namespace core {\nstruct Vec2 {};\n#define MAX_LEN 64\nint compute_sum(int a, int b) {\n    return a + b;\n}\n";
    let cpp_syms = extract_symbols("math.cpp", cpp);
    assert!(
        cpp_syms
            .iter()
            .any(|s| s.name == "core" && s.kind == SymbolKind::Module)
    );
    assert!(
        cpp_syms
            .iter()
            .any(|s| s.name == "Vec2" && s.kind == SymbolKind::Struct)
    );
    assert!(
        cpp_syms
            .iter()
            .any(|s| s.name == "MAX_LEN" && s.kind == SymbolKind::Const)
    );
    assert!(
        cpp_syms
            .iter()
            .any(|s| s.name == "compute_sum" && s.kind == SymbolKind::Function)
    );

    let md = "# Title\n```rust\n# Not a heading\n```\n## Section Two\n";
    let md_syms = extract_symbols("README.md", md);
    assert_eq!(md_syms.len(), 2);
    assert_eq!(md_syms[0].name, "Title");
    assert_eq!(md_syms[1].name, "Section Two");

    let filtered = filter_symbols(&rs_syms, "runa", 5);
    assert_eq!(filtered[0].symbol.name, "run_app");
}

#[test]
fn keyboard_navigation_wraps_tracks_scroll_window_accepts_and_cancels() {
    let paths: Vec<String> = (0..15).map(|i| format!("src/file_{i:02}.rs")).collect();
    let index = Arc::new(WorkspaceFileIndex::from_paths(paths, 7));
    let mut state = QuickOpenState::new();
    state.set_workspace_gen(7);
    state.apply_index_snapshot(index);
    state.open_with_mode(QuickOpenMode::Files);
    assert_eq!(state.max_visible, DEFAULT_MAX_VISIBLE_ROWS);

    // Wrap upward from 0 jumps to last row and scrolls window to bottom.
    state.select_prev();
    assert_eq!(state.selected, 14);
    assert_eq!(state.scroll_offset, 5);
    let (offset, window) = state.visible_window();
    assert_eq!(offset, 5);
    assert_eq!(window.len(), 10);

    // Wrap downward from last row returns to 0 and resets scroll offset.
    state.select_next();
    assert_eq!(state.selected, 0);
    assert_eq!(state.scroll_offset, 0);

    // Typing resets selection back to 0.
    state.select_next();
    assert_eq!(state.selected, 1);
    state.push_text("file_03");
    assert_eq!(state.selected, 0);
    assert_eq!(
        state.accept_selected(),
        Some(QuickOpenAccept::OpenFile {
            path: "src/file_03.rs".to_owned()
        })
    );
    assert!(!state.open);

    state.open_with_mode(QuickOpenMode::GoToLine);
    state.set_active_document_context("a.rs", "hello\nworld\n", 2);
    state.push_text("2:4");
    assert_eq!(
        state.accept_selected(),
        Some(QuickOpenAccept::GoToLine { line: 2, col: 4 })
    );
}

#[test]
fn stale_workspace_gen_is_discarded_and_scanner_respects_gitignore() {
    let mut coord = FileIndexCoordinator::new();
    let root = temp_test_dir("gen_fence");
    let _ = fs::create_dir_all(root.join("src"));
    let _ = fs::create_dir_all(root.join("target/debug"));
    let _ = fs::create_dir_all(root.join("node_modules/pkg"));
    let _ = fs::create_dir_all(root.join(".git/objects"));
    let _ = fs::write(root.join(".gitignore"), "*.log\nignored_dir/\n");
    let _ = fs::create_dir_all(root.join("ignored_dir"));
    let _ = fs::write(root.join("src/main.rs"), "fn main() {}");
    let _ = fs::write(root.join("debug.log"), "noise");
    let _ = fs::write(root.join("ignored_dir/skip.rs"), "skip");
    let _ = fs::write(root.join("target/debug/out.bin"), "bin");
    let _ = fs::write(root.join("node_modules/pkg/index.js"), "js");
    let _ = fs::write(root.join(".git/objects/ab"), "git");

    let cancel = AtomicBool::new(false);
    let active_gen = AtomicU64::new(3);
    let scanned = scan_workspace_index(&root, 3, &cancel, &active_gen).ok();
    assert!(scanned.is_some());
    if let Some(idx) = scanned {
        let paths: Vec<String> = idx
            .search_fuzzy("", 20)
            .into_iter()
            .map(|m| m.path)
            .collect();
        assert!(paths.contains(&"src/main.rs".to_owned()));
        assert!(!paths.iter().any(|p| p.ends_with(".log")));
        assert!(!paths.iter().any(|p| p.starts_with("ignored_dir/")));
        assert!(!paths.iter().any(|p| p.starts_with("target/")));
        assert!(!paths.iter().any(|p| p.starts_with("node_modules/")));
        assert!(!paths.iter().any(|p| p.starts_with(".git/")));
    }

    // Cancelled scan exits early with empty index.
    let aborted = AtomicBool::new(true);
    let empty = scan_workspace_index(&root, 3, &aborted, &active_gen).ok();
    assert!(empty.is_some_and(|idx| idx.is_empty()));

    // Coordinator rejects stale generation commits and accepts current generation.
    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_ref = Arc::clone(&wake_count);
    coord.set_wake_callback(Arc::new(move || {
        wake_ref.fetch_add(1, Ordering::AcqRel);
    }));
    coord.start_scan(root.clone(), 10);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut ready = None;
    while std::time::Instant::now() < deadline {
        if let Some(snap) = coord.poll() {
            ready = Some(snap);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ready.is_some());
    assert_eq!(coord.state(), IndexWorkerState::Ready);
    assert!(wake_count.load(Ordering::Acquire) >= 1);

    // Stale generation snapshot is strictly rejected.
    let stale = WorkspaceFileIndex::from_paths(vec!["old.rs".to_owned()], 9);
    assert!(!coord.try_commit_snapshot_for_test(stale));
    assert_eq!(coord.workspace_gen(), 10);

    let mut state = QuickOpenState::new();
    state.set_workspace_gen(10);
    assert!(
        !state.apply_index_snapshot(Arc::new(WorkspaceFileIndex::from_paths(
            vec!["stale.rs".to_owned()],
            9,
        )))
    );
    assert_eq!(state.workspace_gen, 10);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn empty_query_boosts_mru_files_with_recent_badge_and_switches_prefixes_cleanly() {
    let index = Arc::new(WorkspaceFileIndex::from_paths(
        vec!["a.rs".to_owned(), "b.rs".to_owned(), "c.rs".to_owned()],
        1,
    ));
    let mut state = QuickOpenState::new();
    state.set_workspace_gen(1);
    assert!(state.apply_index_snapshot(index));
    state.mru.record_file("c.rs");
    state.mru.record_file("b.rs");
    state.open_with_mode(QuickOpenMode::Files);

    assert_eq!(state.items[0].title, "b.rs");
    assert_eq!(state.items[1].title, "c.rs");
    assert!(!state.items[0].badge.is_empty());
    assert!(state.items[2].badge.is_empty());

    // Seamless prefix switching across ASCII and full-width Chinese IME prefixes.
    state.set_query(">".to_owned());
    assert_eq!(state.mode(), QuickOpenMode::Commands);
    state.set_query("\u{ff1e}".to_owned());
    assert_eq!(state.mode(), QuickOpenMode::Commands);
    state.set_query("@".to_owned());
    assert_eq!(state.mode(), QuickOpenMode::Symbols);
    state.set_query("\u{ff20}".to_owned());
    assert_eq!(state.mode(), QuickOpenMode::Symbols);
    state.set_query(":42".to_owned());
    assert_eq!(state.mode(), QuickOpenMode::GoToLine);
    state.set_query("".to_owned());
    assert_eq!(state.mode(), QuickOpenMode::Files);
}

#[test]
fn tab_shell_reveal_active_tab_resets_manual_scroll_on_switch() {
    let mut shell = crate::workbench_app::tabs_state::TabShellState {
        last_active_view: Some(1),
        ..Default::default()
    };
    shell.scroll_tabs_by(8, 20);
    assert_eq!(shell.scroll_offset, 8);
    // Same active view keeps manual scroll intact.
    shell.reveal_active_tab(Some(1));
    assert_eq!(shell.scroll_offset, 8);
    // Switching active tab resets manual offset so the new active tab is auto-revealed.
    shell.reveal_active_tab(Some(15));
    assert_eq!(shell.scroll_offset, 0);
    assert_eq!(shell.last_active_view, Some(15));
}
