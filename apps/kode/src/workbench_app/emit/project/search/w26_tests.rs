// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 26 regression tests verifying unified `ReplacementTemplate` expansion across preview,
//! disk files, dirty buffers, untitled buffers, and single-hit replace, plus `preserve_case`,
//! `include_ignored`, and file-type icon resolution on search file-group headers.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::search::{ReplaceReloadAction, SearchQuery};
use kpui::prelude::WindowId;

use crate::search_panel::replace::preview::{ReplacePreviewOptions, build_replace_preview_with_template};
use crate::search_panel::replace::{ReplaceMatchSpan, ReplacementTemplate, replace_spans_in_text_with_template};
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::messages::{Command, WorkbenchMsg, WorkbenchState};

static W26_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

struct W26TempDir {
    root: PathBuf,
}

impl W26TempDir {
    fn new(label: &str) -> Self {
        let seq = W26_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("kode-w26-{label}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let root = fs::canonicalize(&dir).unwrap();
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full, content).unwrap();
        full
    }
}

impl Drop for W26TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn wait_search_complete(wb: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = wb.poll_async_services();
        if wb.search_state() == crate::search_panel::SearchPanelState::Complete {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn regex_capture_groups_replace_identically_in_preview_and_disk_files() {
    let ws = W26TempDir::new("disk-regex");
    let file = ws.write("lib.rs", "let a = alpha_old + beta_old;\nlet b = gamma_old;\n");

    let mut wb = KodeWorkbench::new(&ws.root).unwrap();
    wb.search_with_options(SearchQuery::new(r"(\w+)_old").with_regex(true).with_case_sensitive(true))
        .unwrap();
    wait_search_complete(&mut wb);

    let targets = wb.grouped_replace_targets();
    let (snaps, issues) = wb.capture_global_replace_snapshots(wb.workspace_gen(), targets);
    assert!(issues.is_empty(), "unexpected snapshot issues: {issues:?}");
    let template = ReplacementTemplate::new(
        r"(\w+)_old",
        "$1_new",
        ReplacePreviewOptions {
            case_sensitive: true,
            is_regex: true,
            preserve_case: false,
        },
    );

    let preview = build_replace_preview_with_template(&snaps, &template);
    assert_eq!(preview.total_files, 1);
    assert_eq!(preview.files[0].diffs[0].after, "let a = alpha_new + beta_new;");
    assert_eq!(preview.files[0].diffs[1].after, "let b = gamma_new;");

    let (report, _) = wb.execute_confirmed_global_replace_actions_with_template(&snaps, &template);
    assert_eq!(report.replaced_matches, 3);
    let on_disk = fs::read_to_string(&file).unwrap();
    assert_eq!(on_disk, "let a = alpha_new + beta_new;\nlet b = gamma_new;\n");
    assert!(!on_disk.contains("$1"));
}

#[test]
fn regex_capture_groups_replace_in_dirty_buffer_and_single_hit() {
    let ws = W26TempDir::new("dirty-single");
    ws.write("dirty.rs", "fn old() {}\n");
    ws.write("single.rs", "let x = first_old;\nlet y = second_old;\n");

    let mut wb = KodeWorkbench::new(&ws.root).unwrap();
    wb.open_file("dirty.rs").unwrap();
    wb.insert_text_at_cursor("let d = alpha_old;\nlet e = beta_old;\n").unwrap();
    wb.search_with_options(SearchQuery::new(r"(\w+)_old").with_regex(true).with_case_sensitive(true))
        .unwrap();
    wait_search_complete(&mut wb);

    let template = ReplacementTemplate::new(
        r"(\w+)_old",
        "$1_new",
        ReplacePreviewOptions {
            case_sensitive: true,
            is_regex: true,
            preserve_case: false,
        },
    );
    let dirty_targets: Vec<_> = wb
        .grouped_replace_targets()
        .into_iter()
        .filter(|(path, _)| path == "dirty.rs")
        .collect();
    let (dirty_snaps, _) = wb.capture_global_replace_snapshots(wb.workspace_gen(), dirty_targets);
    let (dirty_report, _) =
        wb.execute_confirmed_global_replace_actions_with_template(&dirty_snaps, &template);
    assert_eq!(dirty_report.replaced_matches, 2);
    let dirty_text = wb.active_buffer().unwrap().read_text().unwrap();
    assert!(dirty_text.contains("let d = alpha_new;"), "{dirty_text}");
    assert!(dirty_text.contains("let e = beta_new;"), "{dirty_text}");
    assert!(!dirty_text.contains("$1"));

    // Single-hit replace expands capture groups instead of inserting literal "$1_new".
    let single_hit = wb
        .all_search_hits()
        .iter()
        .find(|h| h.path == "single.rs" && h.line == 2)
        .cloned()
        .expect("single.rs line 2 hit");
    let action = wb
        .replace_single_hit_with_template(
            &single_hit.path,
            single_hit.line,
            single_hit.column,
            &template,
        )
        .unwrap();
    assert!(matches!(action, ReplaceReloadAction::ReloadedClean(_)));
    let single_disk = fs::read_to_string(ws.root.join("single.rs")).unwrap();
    assert_eq!(single_disk, "let x = first_old;\nlet y = second_new;\n");
}

#[test]
fn regex_capture_groups_replace_in_untitled_buffers_and_single_untitled_hit() {
    let ws = W26TempDir::new("untitled-regex");
    ws.write("seed.rs", "fn seed() {}\n");

    let mut wb = KodeWorkbench::new(&ws.root).unwrap();
    wb.open_search_results_in_editor_tab("demo").unwrap();
    wb.insert_text_at_cursor("alpha_old beta_old\n").unwrap();
    let template = ReplacementTemplate::new(
        r"(\w+)_old",
        "$1_new",
        ReplacePreviewOptions {
            case_sensitive: true,
            is_regex: true,
            preserve_case: false,
        },
    );
    let (docs, matches) = wb.replace_open_untitled_buffers_with_template(&template);
    assert_eq!(docs, 1);
    assert_eq!(matches, 2);
    let text = wb.active_buffer().unwrap().read_text().unwrap();
    assert!(text.contains("alpha_new beta_new"), "{text}");
    assert!(!text.contains("$1"));

    // Also verify single-hit untitled replacement expands capture groups.
    wb.insert_text_at_cursor("gamma_old\n").unwrap();
    wb.search_with_options(SearchQuery::new(r"(\w+)_old").with_regex(true).with_case_sensitive(true))
        .unwrap();
    wait_search_complete(&mut wb);
    if let Some(uhit) = wb
        .all_search_hits()
        .iter()
        .find(|h| h.path.to_ascii_lowercase().starts_with("untitled"))
        .cloned()
    {
        let res = wb
            .replace_single_hit_with_template(&uhit.path, uhit.line, uhit.column, &template)
            .unwrap();
        assert!(matches!(res, ReplaceReloadAction::ReloadedClean(_)));
        let updated = wb.active_buffer().unwrap().read_text().unwrap();
        assert!(updated.contains("gamma_new"), "{updated}");
        assert!(!updated.contains("$1"));
    }
}

#[test]
fn preserve_case_transforms_lower_title_and_upper_identically() {
    let source = "foo Foo FOO";
    let spans = vec![
        ReplaceMatchSpan { start_byte: 0, end_byte: 3, expected_text: "foo".to_owned() },
        ReplaceMatchSpan { start_byte: 4, end_byte: 7, expected_text: "Foo".to_owned() },
        ReplaceMatchSpan { start_byte: 8, end_byte: 11, expected_text: "FOO".to_owned() },
    ];
    let template = ReplacementTemplate::new(
        "foo",
        "bar",
        ReplacePreviewOptions {
            case_sensitive: false,
            is_regex: false,
            preserve_case: true,
        },
    );
    let (out, count) = replace_spans_in_text_with_template(source, &spans, &template).unwrap();
    assert_eq!(count, 3);
    assert_eq!(out, "bar Bar BAR");
}

#[test]
fn include_ignored_toggle_controls_gitignore_traversal_and_command_roundtrip() {
    let ws = W26TempDir::new("ignored");
    ws.write(".gitignore", "ignored.rs\n");
    ws.write("visible.rs", "let hit = secret_tok;\n");
    ws.write("ignored.rs", "let hidden = secret_tok;\n");

    let controller = Rc::new(RefCell::new(KodeWorkbench::new(&ws.root).unwrap()));
    let mut state = WorkbenchState::new(controller, WindowId::INVALID);
    state.shell.search_query = "secret_tok".to_owned();

    assert_eq!(
        Command::decode(Command::SearchToggleIncludeIgnored.raw()),
        WorkbenchMsg::SearchToggleIncludeIgnored
    );
    assert_eq!(
        Command::decode(Command::SearchTogglePreserveCase.raw()),
        WorkbenchMsg::SearchTogglePreserveCase
    );

    let default_q = crate::workbench_app::input::build_live_search_query(&state);
    assert!(default_q.respect_gitignore);
    state.shell.w6.search_view.scope.include_ignored = true;
    let ignored_q = crate::workbench_app::input::build_live_search_query(&state);
    assert!(!ignored_q.respect_gitignore);

    state.controller.borrow_mut().search_with_options(ignored_q).unwrap();
    wait_search_complete(&mut state.controller.borrow_mut());
    let paths: Vec<String> = state
        .controller
        .borrow()
        .all_search_hits()
        .iter()
        .map(|h| h.path.clone())
        .collect();
    assert!(paths.iter().any(|p| p == "ignored.rs"), "expected ignored.rs in {paths:?}");
}

#[test]
fn file_type_icons_differ_for_distinct_extensions_in_search_headers() {
    use crate::icons::file_icons::{EntryKind, classify_entry_icon};
    use crate::icons::theme::IconThemeId;

    let rs = classify_entry_icon("lib.rs", EntryKind::File);
    let md = classify_entry_icon("README.md", EntryKind::File);
    let json = classify_entry_icon("package.json", EntryKind::File);
    assert_ne!(rs, md);
    assert_ne!(rs, json);
    let theme = IconThemeId::from_config("lucide");
    assert_ne!(theme.icon_source(rs), theme.icon_source(md));
}
