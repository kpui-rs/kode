// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 35 Find Window grouped file tree, theme contrast, toolbar summary, jump span, and dismiss tests.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kode_core::WorkbenchSettings;
use kpui::prelude::{HeadlessHost, Px, SemanticRole, Size, Tx, ValueState, WindowId};

use super::tree::{compute_header_path_budgets, format_group_match_count};
use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::common::key as make_key;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState, reduce_workbench};
use crate::workbench_app::shell_state::{ActiveInput, DockArea, PanelId, SettingsState};
use crate::workbench_app::theme::UiTheme;

static W35_SEARCH_SEQ: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let seq = W35_SEARCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("kode-w35-search-{label}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("apps/kode/src/deep/module")).unwrap_or_else(|e| panic!("{e}"));
        fs::write(
            dir.join("apps/kode/src/deep/module/finder.rs"),
            "fn one() { let needle_w35 = 1; }\nfn two() { let needle_w35 = 2; }\nfn three() { let needle_w35 = 3; }\n",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.join("other.rs"), "pub const X: &str = \"needle_w35\";\n")
            .unwrap_or_else(|e| panic!("{e}"));
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn lum(c: kpui::types::Color) -> f32 {
    let [r, g, b, _] = c.to_rgba8_premul();
    let lin = |ch: u8| {
        let v = f32::from(ch) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast(a: kpui::types::Color, b: kpui::types::Color) -> f32 {
    let (l1, l2) = (lum(a), lum(b));
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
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
fn match_count_badge_contrast_passes_wcag_aa_in_dark_and_light_themes() {
    assert_eq!(format_group_match_count(1), "1 match");
    assert_eq!(format_group_match_count(3), "3 matches");
    for theme in [UiTheme::Dark, UiTheme::Light] {
        let colors = theme.colors();
        let ratio = contrast(colors.text_body, colors.active_row);
        assert!(
            ratio >= 4.5,
            "{theme:?} count badge contrast (text_body on active_row) must be >= 4.5, got {ratio:.2}"
        );
    }
    let (narrow_base, narrow_parent) = compute_header_path_budgets(260.0, 13);
    let (wide_base, wide_parent) = compute_header_path_budgets(1440.0, 13);
    assert!(wide_base > narrow_base && wide_parent > narrow_parent);
    assert!(wide_base + wide_parent >= 90, "wide bottom dock should show full relative paths");
}

#[test]
fn bottom_find_window_emits_icons_badges_expand_collapse_a11y_and_inline_summary() {
    let ws = Scratch::new("bottom-emit");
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
        .search("needle_w35")
        .unwrap_or_else(|e| panic!("search: {e}"));
    wait_search_complete(&mut session.controller.borrow_mut());
    session
        .dispatch_message(WorkbenchMsg::MovePanel(PanelId::Search, DockArea::Bottom))
        .unwrap_or_else(|e| panic!("move to bottom: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild: {e}"));

    let root = make_key("kode/search");
    assert_bottom_find_toolbar_and_header(&session, root);
    assert_collapse_and_expand_all(&mut session, root);
}

fn assert_bottom_find_toolbar_and_header(
    session: &crate::fixture::WorkbenchSession<HeadlessHost>,
    root: kpui::prelude::NodeKey,
) {
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scopes.bottom)
        .unwrap_or_else(|| panic!("missing bottom slots"));
    let a11y_labels: Vec<(SemanticRole, String)> = slots
        .iter()
        .enumerate()
        .filter_map(|(i, _)| {
            session.runtime.kernel().committed_a11y(session.scopes.bottom, i as u32)
                .map(|(r, n)| (r, n.to_owned()))
        })
        .collect();
    for expected in ["Collapse All", "Expand All", "Exclude file", "Exclude match"] {
        assert!(
            a11y_labels.iter().any(|(r, n)| *r == SemanticRole::Button && n == expected),
            "missing {expected:?} button a11y in {a11y_labels:?}"
        );
    }
    let summary_slot = slots.iter().find(|s| s.key == root.child(60)).unwrap_or_else(|| panic!("missing inline summary"));
    let summary_text = session.runtime.kernel().committed_text(session.scopes.bottom, summary_slot).unwrap_or_default();
    assert!(summary_text.contains("4 matches") || summary_text.contains('4'), "got {summary_text:?}");
    let first_header = root.child(0x1000_0000);
    let badge_slot = slots.iter().find(|s| s.key == first_header.child(7)).unwrap_or_else(|| panic!("missing badge"));
    let badge_text = session.runtime.kernel().committed_text(session.scopes.bottom, badge_slot).unwrap_or_default();
    assert!(badge_text == "3 matches" || badge_text == "1 match", "unexpected badge: {badge_text:?}");
    assert!(slots.iter().any(|s| s.key == first_header.child(2)), "file header must emit file-type icon slot");
}

fn assert_collapse_and_expand_all(
    session: &mut crate::fixture::WorkbenchSession<HeadlessHost>,
    root: kpui::prelude::NodeKey,
) {
    session.dispatch_message(WorkbenchMsg::SearchCollapseAll).unwrap_or_else(|e| panic!("collapse all: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild collapsed: {e}"));
    let collapsed = session.runtime.kernel().committed_scope_slots(session.scopes.bottom).unwrap_or(&[]);
    assert!(!collapsed.iter().any(|s| s.key == root.child(0x2000_0000)), "Collapse All must hide hit rows");
    session.dispatch_message(WorkbenchMsg::SearchExpandAll).unwrap_or_else(|e| panic!("expand all: {e}"));
    session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("rebuild expanded: {e}"));
    let expanded = session.runtime.kernel().committed_scope_slots(session.scopes.bottom).unwrap_or(&[]);
    assert!(expanded.iter().any(|s| s.key == root.child(0x2000_0000)), "Expand All must restore hit rows");
}

#[test]
fn open_location_highlights_search_match_span_and_dismiss_excludes_hit() {
    let ws = Scratch::new("jump-dismiss");
    let wb = KodeWorkbench::new(&ws.0).unwrap_or_else(|e| panic!("wb: {e}"));
    let mut state = ValueState(WorkbenchState::new(
        std::rc::Rc::new(std::cell::RefCell::new(wb)),
        WindowId::INVALID,
    ));
    state
        .0
        .controller
        .borrow_mut()
        .search("needle_w35")
        .unwrap_or_else(|e| panic!("search: {e}"));
    wait_search_complete(&mut state.0.controller.borrow_mut());
    let first = state.0.controller.borrow().all_search_hits()[0].clone();
    let loc_id = state
        .0
        .paths
        .borrow_mut()
        .intern_location(&first.path, first.line, first.column);
    reduce_workbench(&mut state, WorkbenchMsg::OpenLocation(loc_id), &mut Tx::new())
        .unwrap_or_else(|e| panic!("open location: {e:?}"));

    let sel = state
        .0
        .controller
        .borrow()
        .active_selected_text()
        .unwrap_or_default();
    assert_eq!(sel, "needle_w35", "jumping from search hit must highlight matched span");

    // Dismissing via Shift+Delete excludes the selected hit via Wave 26 dismissed_hits SSOT.
    state.0.shell.activate_panel(PanelId::Search);
    state.0.shell.active_input = ActiveInput::Search;
    state.0.shell.w6.search_view.modal.selected_index = 0;
    let before = state
        .0
        .shell
        .w6
        .search_view
        .visible_hit_count(state.0.controller.borrow().all_search_hits());
    assert!(crate::workbench_app::input::handle_platform_event(
        &mut state.0,
        &kpui::platform::PlatformEvent::KeyInput {
            window: WindowId::INVALID,
            virtual_key: 0x2E,
            pressed: true,
            modifiers: 1,
        },
    ));
    let after = state
        .0
        .shell
        .w6
        .search_view
        .visible_hit_count(state.0.controller.borrow().all_search_hits());
    assert_eq!(after + 1, before);
    assert!(
        state
            .0
            .shell
            .w6
            .search_view
            .is_hit_dismissed(&first.path, first.line, first.column)
    );
}
