// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 36 Search tree snippet windowing and per-file `Replace in File` regression tests.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kode_core::search::SearchQuery;
use kpui::kernel::Slot;
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, Tx, ValueState, WindowId};

use super::snippet::{SnippetBudgetLayout, compute_snippet_max_chars, format_hit_snippet};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::search_panel::SearchPanelState;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::common::key as make_key;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::shell_state::SettingsState;

static W36_SEARCH_SEQ: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let seq = W36_SEARCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w36-search-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait_search_complete(wb: &mut KodeWorkbench) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = wb.poll_async_services();
        if wb.search_state() == SearchPanelState::Complete {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn short_indented_line_shows_full_text_without_ellipses() {
    let raw = "    pub fn shared_token() -> i32 { 1 }\r\n";
    let token = "shared_token";
    let ms = raw.find(token).unwrap_or_else(|| panic!("token missing"));
    let me = ms + token.len();

    let (snippet, range) = format_hit_snippet(raw, ms, me, 40);
    assert_eq!(snippet, "pub fn shared_token() -> i32 { 1 }");
    assert!(!snippet.contains('…'), "unexpected ellipsis: {snippet:?}");
    let (s, e) = range.unwrap_or_else(|| panic!("missing highlight range"));
    assert_eq!(&snippet[s as usize..e as usize], token);
}

#[test]
fn default_left_dock_preserves_leading_prefix_without_spurious_ellipsis() {
    let layout = SnippetBudgetLayout {
        flat: false,
        has_replace: true,
        has_dismiss: true,
    };
    let max_chars = compute_snippet_max_chars(268.0, 13, layout);
    assert!(
        max_chars >= 26,
        "default 268 px left dock should hold >= 26 chars, got {max_chars}"
    );
    let raw = "pub fn shared_token() -> i32 { 1 }";
    let token = "shared_token";
    let ms = raw.find(token).unwrap_or_else(|| panic!("token missing"));
    let (snippet, range) = format_hit_snippet(raw, ms, ms + token.len(), max_chars);
    assert!(
        snippet.starts_with("pub fn shared_token"),
        "expected full leading prefix without leading ellipsis, got {snippet:?}"
    );
    assert!(!snippet.starts_with('…'), "unexpected leading ellipsis: {snippet:?}");
    let (s, e) = range.unwrap_or_else(|| panic!("missing highlight range"));
    assert_eq!(&snippet[s as usize..e as usize], token);
}

#[test]
fn windowing_adds_ellipses_only_on_truncated_sides_and_keeps_utf8_offsets() {
    // Match near start of a long line -> trailing ellipsis only.
    let near_start = "pub fn shared_token() -> Result<VeryLongReturnType, CustomError> { todo }";
    let ms = near_start
        .find("shared_token")
        .unwrap_or_else(|| panic!("missing token"));
    let (s1, r1) = format_hit_snippet(near_start, ms, ms + 12, 28);
    assert!(!s1.starts_with('…'), "should not truncate start: {s1:?}");
    assert!(s1.ends_with('…'), "should truncate end: {s1:?}");
    let (a, b) = r1.unwrap_or_else(|| panic!("missing highlight"));
    assert_eq!(&s1[a as usize..b as usize], "shared_token");

    // Match in middle of a long line -> both leading and trailing ellipses.
    let middle = "alpha_beta_gamma_delta_epsilon target_needle_token zeta_eta_theta_iota_kappa";
    let mm = middle
        .find("target_needle_token")
        .unwrap_or_else(|| panic!("missing middle token"));
    let (s2, r2) = format_hit_snippet(middle, mm, mm + 19, 28);
    assert!(s2.starts_with('…'), "expected leading ellipsis: {s2:?}");
    assert!(s2.ends_with('…'), "expected trailing ellipsis: {s2:?}");
    let (a, b) = r2.unwrap_or_else(|| panic!("missing highlight"));
    assert_eq!(&s2[a as usize..b as usize], "target_needle_token");

    // Match near end of a CJK line -> leading ellipsis only and exact UTF-8 byte range.
    let cjk_end = "    let message = \"前缀文本非常长需要滚动到末尾查找 目标令牌\";";
    let token = "目标令牌";
    let cm = cjk_end.find(token).unwrap_or_else(|| panic!("missing CJK token"));
    let (s3, r3) = format_hit_snippet(cjk_end, cm, cm + token.len(), 18);
    assert!(s3.starts_with('…'), "expected leading ellipsis on CJK line: {s3:?}");
    assert!(!s3.ends_with('…'), "unexpected trailing ellipsis at EOL: {s3:?}");
    let (a, b) = r3.unwrap_or_else(|| panic!("missing CJK highlight"));
    assert_eq!(&s3[a as usize..b as usize], token);
}

#[test]
fn per_file_replace_button_renders_only_when_replace_expanded() {
    let ws = Scratch::new("replace-btn");
    fs::write(ws.0.join("alpha.rs"), "let old_val = 1;\n").unwrap_or_else(|e| panic!("{e}"));
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        SettingsState::default(),
        host,
        &ws.0,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    session
        .controller
        .borrow_mut()
        .search("old_val")
        .unwrap_or_else(|e| panic!("search: {e}"));
    wait_search_complete(&mut session.controller.borrow_mut());
    session
        .dispatch_message(WorkbenchMsg::ToggleLeftPanel(
            crate::workbench_app::shell_state::PanelId::Search,
        ))
        .unwrap_or_else(|e| panic!("open search: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild closed replace: {e}"));

    let header_key = make_key("kode/search").child(0x1000_0000);
    let btn_key = header_key.child(10);
    let closed_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or_else(|| panic!("missing left slots"));
    assert!(
        !closed_slots.iter().any(|s| s.key == btn_key),
        "per-file replace button must stay hidden when replace mode is collapsed"
    );

    session
        .dispatch_message(WorkbenchMsg::SearchToggleReplace)
        .unwrap_or_else(|e| panic!("expand replace: {e}"));
    session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild open replace: {e}"));
    let open_slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.left)
        .unwrap_or_else(|| panic!("missing left slots"));
    let (idx, slot) = open_slots
        .iter()
        .enumerate()
        .find(|(_, s)| s.key == btn_key)
        .unwrap_or_else(|| panic!("per-file replace button missing in replace mode"));
    assert_ne!(slot.binding, Slot::NONE_INDEX, "button must be clickable");
    let a11y = session
        .runtime
        .kernel()
        .committed_a11y(session.scopes.left, idx as u32);
    assert_eq!(
        a11y.map(|(r, n)| (r, n.to_owned())),
        Some((SemanticRole::Button, "Replace all in file".to_owned()))
    );
}

#[test]
fn per_file_replace_respects_dismissed_hits_other_file_regex_and_open_buffer() {
    let ws = Scratch::new("replace-regex");
    let alpha_orig = "let a = item_10;\nlet b = item_20;\nlet c = item_30;\n";
    let beta_orig = "let d = item_40;\nlet e = item_50;\n";
    fs::write(ws.0.join("alpha.rs"), alpha_orig).unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("beta.rs"), beta_orig).unwrap_or_else(|e| panic!("{e}"));

    let mut wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("wb: {e}"));
    wb.open_file("alpha.rs").unwrap_or_else(|e| panic!("open alpha: {e}"));
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::INVALID,
    ));

    state.0.shell.search_query = r"item_(\d+)".to_owned();
    state.0.shell.search_regex = true;
    state.0.shell.search_case_sensitive = true;
    state.0.shell.w6.search_view.replace.expanded = true;
    state.0.shell.w6.search_view.replace.replacement = "val_$1".to_owned();

    let query = SearchQuery::new(r"item_(\d+)")
        .with_case_sensitive(true)
        .with_regex(true);
    state
        .0
        .controller
        .borrow_mut()
        .start_live_search(query)
        .unwrap_or_else(|e| panic!("start regex search: {e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());

    // Dismiss line 2 (`item_20`) inside alpha.rs before running per-file Replace.
    state.0.shell.w6.search_view.dismiss_hit("alpha.rs", 2, 9);
    let alpha_id = state.0.paths.borrow_mut().intern("alpha.rs");
    reduce_workbench(&mut state, WorkbenchMsg::SearchReplaceFile(alpha_id), &mut Tx::new())
        .unwrap_or_else(|e| panic!("replace alpha: {e:?}"));

    let expected_alpha = "let a = val_10;\nlet b = item_20;\nlet c = val_30;\n";
    assert_eq!(
        fs::read_to_string(ws.0.join("alpha.rs")).unwrap_or_default(),
        expected_alpha
    );
    assert_eq!(
        fs::read_to_string(ws.0.join("beta.rs")).unwrap_or_default(),
        beta_orig,
        "other file must remain untouched"
    );
    // Open editor buffer for alpha.rs must reflect the reloaded replacement immediately.
    let canon_alpha = fs::canonicalize(ws.0.join("alpha.rs")).unwrap_or_else(|e| panic!("{e}"));
    let live_alpha = state
        .0
        .controller
        .borrow()
        .active_doc_text_for_key(&kode_core::services::ResourceKey::File(canon_alpha))
        .unwrap_or_default();
    assert_eq!(live_alpha, expected_alpha);

    // Search tree should now have zero visible hits for alpha.rs and keep beta.rs hits visible.
    let controller = state.0.controller.borrow();
    let visible = state
        .0
        .shell
        .w6
        .search_view
        .visible_hits(controller.all_search_hits());
    assert!(visible.iter().all(|h| h.path == "beta.rs"));
    assert_eq!(visible.len(), 2);
}

#[test]
fn per_file_replace_preserves_case_when_enabled() {
    let ws = Scratch::new("replace-case");
    fs::write(ws.0.join("one.rs"), "let x = foo;\nlet y = Foo;\nlet z = FOO;\n")
        .unwrap_or_else(|e| panic!("{e}"));
    fs::write(ws.0.join("two.rs"), "let w = foo;\n").unwrap_or_else(|e| panic!("{e}"));
    let wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = ValueState(WorkbenchState::new(
        Rc::new(RefCell::new(wb)),
        WindowId::INVALID,
    ));
    state.0.shell.search_query = "foo".to_owned();
    state.0.shell.search_case_sensitive = false;
    state.0.shell.w6.search_view.replace.expanded = true;
    state.0.shell.w6.search_view.replace.preserve_case = true;
    state.0.shell.w6.search_view.replace.replacement = "bar".to_owned();
    let q = SearchQuery::new("foo").with_case_sensitive(false);
    state
        .0
        .controller
        .borrow_mut()
        .start_live_search(q)
        .unwrap_or_else(|e| panic!("search: {e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());

    let one_id = state.0.paths.borrow_mut().intern("one.rs");
    reduce_workbench(&mut state, WorkbenchMsg::SearchReplaceFile(one_id), &mut Tx::new())
        .unwrap_or_else(|e| panic!("replace one: {e:?}"));

    assert_eq!(
        fs::read_to_string(ws.0.join("one.rs")).unwrap_or_default(),
        "let x = bar;\nlet y = Bar;\nlet z = BAR;\n"
    );
    assert_eq!(
        fs::read_to_string(ws.0.join("two.rs")).unwrap_or_default(),
        "let w = foo;\n"
    );
}
