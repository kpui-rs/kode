// @author kongweiguang
#![deny(unsafe_code)]

//! Wave 25 unit and integration tests for interactive statusbar breadcrumbs.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::actions::dd11::resolve_symbol_chain;
use super::super::actions::{StatusbarMsg, reduce_statusbar};
use super::super::breadcrumbs::{
    CollapsedSegment, collapse_breadcrumb_segments, is_untitled_path, parse_breadcrumb_segments,
    special_breadcrumb,
};
use super::super::types::SegmentKind;
use crate::icons::KodeIcon;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::emit::project::outline::symbol_kind_icon;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::model::OutlineRow;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::{ActiveInput, DockArea, PanelId};
use kpui::types::WindowId;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn temp_workspace(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kode-w25-bc-{tag}-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/nested")).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(
        dir.join("src/nested/mod.rs"),
        "pub struct Service {}\n\nimpl Service {\n    pub fn run(&self) {}\n}\n",
    )
    .unwrap_or_else(|e| panic!("write mod.rs: {e}"));
    std::fs::write(dir.join("src/nested/helper.rs"), "pub fn help() {}\n")
        .unwrap_or_else(|e| panic!("write helper.rs: {e}"));
    dir
}

#[test]
fn parse_segments_strips_verbatim_prefix_and_handles_special_tabs() {
    let raw = r"\\?\C:\repo\src\nested\mod.rs";
    let segments = parse_breadcrumb_segments(raw, &[]);
    assert!(!segments.iter().any(|s| s.label.contains(r"\\?\")));
    assert_eq!(
        segments.last().map(|s| s.label.as_str()),
        Some("mod.rs")
    );
    assert!(matches!(
        segments.last().map(|s| &s.kind),
        Some(SegmentKind::File(_))
    ));
    assert!(matches!(
        segments.first().map(|s| &s.kind),
        Some(SegmentKind::Dir(_))
    ));

    let welcome = parse_breadcrumb_segments("Welcome", &[]);
    assert_eq!(welcome.len(), 1);
    assert_eq!(welcome[0].label, "Welcome");
    assert_eq!(welcome[0].kind, SegmentKind::Special);

    assert!(is_untitled_path("Untitled"));
    assert!(is_untitled_path("Untitled-1"));
    assert!(!is_untitled_path("Untitled-notes.md"));
    let untitled = parse_breadcrumb_segments("Untitled-2", &[]);
    assert_eq!(untitled.len(), 1);
    assert_eq!(untitled[0].label, "Untitled-2");
    assert_eq!(untitled[0].kind, SegmentKind::Special);

    let settings = special_breadcrumb("Settings".to_owned(), KodeIcon::Settings, &[]);
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0].icon, KodeIcon::Settings);
    assert_eq!(settings[0].kind, SegmentKind::Special);
}

#[test]
fn collapse_truncates_leading_folders_first_and_retains_file_and_innermost_symbol() {
    let lsp = [kode_lsp::LspDocumentSymbol {
        name: "Service".to_owned(),
        kind: "struct".to_owned(),
        line: 1,
        col: 1,
        children: vec![kode_lsp::LspDocumentSymbol {
            name: "run".to_owned(),
            kind: "method".to_owned(),
            line: 4,
            col: 5,
            children: Vec::new(),
        }],
    }];
    let symbols = resolve_symbol_chain(&lsp, &[], 5);
    let segments = parse_breadcrumb_segments("crates/alpha/beta/gamma/src/service.rs", &symbols);

    // Medium width (320px >= 311px) hides leading folders while preserving nearest parent `src`.
    let medium = collapse_breadcrumb_segments(&segments, 320.0);
    assert!(matches!(
        medium.first(),
        Some(CollapsedSegment::Ellipsis { .. })
    ));
    assert!(medium.iter().any(|entry| matches!(
        entry,
        CollapsedSegment::Item { segment, .. } if segment.label == "src"
    )));
    assert!(medium.iter().any(|entry| matches!(
        entry,
        CollapsedSegment::Item { segment, .. } if segment.label == "service.rs"
    )));
    assert!(medium.iter().any(|entry| matches!(
        entry,
        CollapsedSegment::Item { segment, .. } if segment.label == "run"
    )));

    // Very narrow width still keeps ellipsis, filename, and innermost symbol.
    let tight = collapse_breadcrumb_segments(&segments, 120.0);
    assert!(matches!(
        tight.first(),
        Some(CollapsedSegment::Ellipsis { hidden_paths }) if hidden_paths.len() == 5
    ));
    assert!(tight.iter().any(|entry| matches!(
        entry,
        CollapsedSegment::Item { segment, .. } if segment.label == "service.rs"
    )));
    assert!(tight.iter().any(|entry| matches!(
        entry,
        CollapsedSegment::Item { segment, .. } if segment.label == "run"
    )));
}

#[test]
fn nested_symbol_resolution_selects_innermost_and_never_leaks_previous_child() {
    let lsp = [
        kode_lsp::LspDocumentSymbol {
            name: "OuterA".to_owned(),
            kind: "struct".to_owned(),
            line: 10,
            col: 1,
            children: vec![kode_lsp::LspDocumentSymbol {
                name: "inner_a".to_owned(),
                kind: "fn".to_owned(),
                line: 15,
                col: 5,
                children: Vec::new(),
            }],
        },
        kode_lsp::LspDocumentSymbol {
            name: "OuterB".to_owned(),
            kind: "enum".to_owned(),
            line: 30,
            col: 1,
            children: Vec::new(),
        },
    ];

    assert!(resolve_symbol_chain(&lsp, &[], 5).is_empty());

    let outer_only = resolve_symbol_chain(&lsp, &[], 12);
    assert_eq!(outer_only.len(), 1);
    assert_eq!(outer_only[0].label, "OuterA");
    assert_eq!(outer_only[0].icon, symbol_kind_icon("struct"));

    let nested = resolve_symbol_chain(&lsp, &[], 18);
    assert_eq!(nested.len(), 2);
    assert_eq!(nested[0].label, "OuterA");
    assert_eq!(nested[1].label, "inner_a");
    assert_eq!(nested[1].icon, symbol_kind_icon("fn"));

    let sibling = resolve_symbol_chain(&lsp, &[], 35);
    assert_eq!(sibling.len(), 1);
    assert_eq!(sibling[0].label, "OuterB");
    assert_eq!(sibling[0].icon, symbol_kind_icon("enum"));

    // Local AST fallback picks nearest declaration at or before cursor with semantic icon.
    let local = [
        OutlineRow {
            name: "Widget".to_owned(),
            kind: "struct",
            line: 2,
        },
        OutlineRow {
            name: "draw".to_owned(),
            kind: "fn",
            line: 10,
        },
    ];
    let fallback = resolve_symbol_chain(&[], &local, 14);
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].label, "draw");
    assert_eq!(fallback[0].icon, symbol_kind_icon("fn"));
}

#[test]
fn breadcrumb_routes_round_trip_and_dispatch_folder_symbol_and_focus_actions() {
    for msg in [
        StatusbarMsg::BreadcrumbRevealFolder(3),
        StatusbarMsg::BreadcrumbOpenSymbols,
        StatusbarMsg::BreadcrumbFocusEditor,
    ] {
        assert_eq!(StatusbarMsg::decode(msg.encode()), msg);
    }

    let dir = temp_workspace("routing");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("new wb: {e}"));
    wb.open_file("src/nested/mod.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);

    // Collapse Project dock so folder click must reopen it and reveal/select `src/nested`.
    state.shell.left.open = false;
    reduce_statusbar(&mut state, StatusbarMsg::BreadcrumbRevealFolder(1))
        .unwrap_or_else(|e| panic!("reveal folder: {e}"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while state.controller.borrow().explorer_has_pending() && std::time::Instant::now() < deadline
    {
        let _ = state.controller.borrow_mut().poll_explorer();
        let _ = crate::workbench_app::input::reconcile_explorer_reveal(&mut state);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = crate::workbench_app::input::reconcile_explorer_reveal(&mut state);
    assert!(state.shell.left.open && state.shell.left.active == PanelId::Project);
    assert_eq!(state.shell.placement(PanelId::Project).zone.dock_area(), DockArea::Left);
    assert_eq!(
        state.controller.borrow().explorer_selected_paths(),
        vec!["src/nested".to_owned()]
    );

    // Symbol click opens Go to Symbol (`Ctrl+Shift+O`) with live document symbols loaded.
    reduce_statusbar(&mut state, StatusbarMsg::BreadcrumbOpenSymbols)
        .unwrap_or_else(|e| panic!("open symbols: {e}"));
    assert!(state.shell.w6.quick_open.open);
    assert_eq!(state.shell.w6.quick_open.mode(), QuickOpenMode::Symbols);
    assert!(!state.shell.w6.quick_open.active_symbols.is_empty());

    // Special/editor focus action closes overlays and restores Editor focus.
    reduce_statusbar(&mut state, StatusbarMsg::BreadcrumbFocusEditor)
        .unwrap_or_else(|e| panic!("focus editor: {e}"));
    assert_eq!(state.shell.active_input, ActiveInput::Editor);

    drop(state);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_status_view_exposes_enclosing_local_outline_symbol_without_lsp() {
    let dir = temp_workspace("local-outline");
    let mut wb = KodeWorkbench::new(&dir).unwrap_or_else(|e| panic!("new wb: {e}"));
    wb.open_file("src/nested/mod.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    let _ = wb.poll_services();
    wb.jump_to_line_col(4, 5);
    let status = wb.build_status_view();
    assert_eq!(
        status.outline.last().map(|row| row.name.as_str()),
        Some("run"),
        "expected enclosing local symbol `run`, got {:?}",
        status.outline
    );
    drop(wb);
    let _ = std::fs::remove_dir_all(&dir);
}

fn srgb_luminance(color: kpui::types::Color) -> f32 {
    let [r, g, b, _] = color.to_rgba8_premul();
    let lin = |ch: u8| {
        let v = f32::from(ch) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn wcag_contrast(fg: kpui::types::Color, bg: kpui::types::Color) -> f32 {
    let l1 = srgb_luminance(fg);
    let l2 = srgb_luminance(bg);
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

#[derive(Debug)]
struct PopupWakeHost {
    viewport: kpui::prelude::Size<kpui::prelude::Px>,
    wakes_left: std::sync::atomic::AtomicUsize,
    wake_seen: std::sync::Arc<std::sync::atomic::AtomicBool>,
    drained: std::sync::atomic::AtomicBool,
}

impl kpui::host::RuntimeHost for PopupWakeHost {
    fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> {
        self.viewport
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn present(&mut self, _: &kpui::prelude::FramePlan) -> Result<(), kpui::host::HostError> {
        Ok(())
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities::default()
    }
    fn next_event(
        &mut self,
    ) -> Result<Option<kpui::platform::PlatformEvent>, kpui::host::HostError> {
        if self.drained.load(Ordering::Acquire) || self.wakes_left.load(Ordering::Acquire) == 0 {
            return Ok(None);
        }
        self.wakes_left.fetch_sub(1, Ordering::AcqRel);
        if self.wake_seen.load(Ordering::Acquire) {
            self.drained.store(true, Ordering::Release);
        } else {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(Some(kpui::platform::PlatformEvent::WakeRequested))
    }
}

impl crate::fixture::host::HitTestHostExt for PopupWakeHost {}

fn open_popup_session(
    tag: &str,
) -> (
    std::path::PathBuf,
    crate::fixture::WorkbenchSession<PopupWakeHost>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use kpui::prelude::{Px, Size};
    let dir = temp_workspace(tag);
    std::fs::create_dir_all(dir.join("src/nested/sub_pkg"))
        .unwrap_or_else(|e| panic!("mkdir sub_pkg: {e}"));
    std::fs::write(dir.join("src/nested/demo.rs"), "pub fn a() -> i32 { 1 }\n")
        .unwrap_or_else(|e| panic!("write demo.rs: {e}"));
    let wake_seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let host = PopupWakeHost {
        viewport: Size::new(Px(1280.0), Px(820.0)),
        wakes_left: std::sync::atomic::AtomicUsize::new(80),
        wake_seen: std::sync::Arc::clone(&wake_seen),
        drained: std::sync::atomic::AtomicBool::new(false),
    };
    let mut session = crate::fixture::create_workbench_runtime(
        &kode_core::WorkbenchSettings::default(),
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init failed: {e}"));
    let wake = session
        .controller
        .borrow()
        .wake_handle()
        .unwrap_or_else(|| panic!("expected wake handle"));
    let seen_bg = std::sync::Arc::clone(&wake_seen);
    wake.attach_native_wake(move || seen_bg.store(true, Ordering::Release));
    session
        .controller
        .borrow_mut()
        .open_file("src/nested/demo.rs")
        .unwrap_or_else(|e| panic!("open demo.rs: {e}"));
    let _ = session.runtime.rebuild_frame();
    (dir, session, wake_seen)
}

#[test]
fn breadcrumb_popup_emits_themed_file_and_folder_icons_matching_explorer() {
    use crate::icons::file_icons::{EntryKind, classify_entry_icon};
    use crate::icons::theme::IconThemeId;
    use crate::workbench_app::messages::WorkbenchMsg;
    use kpui::prelude::NodeKey;

    let (dir, mut session, wake_seen) = open_popup_session("popup-icons");
    let icon_theme = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        IconThemeId::from_config(st.0.shell.settings.v5.icon_theme.as_str())
    };
    wake_seen.store(false, Ordering::Release);
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::BreadcrumbClick(2)));
    let _ = session.runtime.run_until_close();

    let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let labels: Vec<&str> = st
        .0
        .shell
        .breadcrumb_dropdown
        .entries
        .iter()
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(labels, vec!["sub_pkg", "demo.rs", "helper.rs", "mod.rs"]);
    assert_eq!(st.0.shell.breadcrumb_dropdown.selected, 1, "demo.rs must be preselected");

    let kernel = session.runtime.kernel();
    let slots = kernel
        .committed_scope_slots(session.scopes.overlay)
        .unwrap_or_else(|| panic!("missing overlay scope slots"));
    let card = NodeKey::from_str("kode/overlay/breadcrumb_popup/card");
    let icon_at = |slot_idx: u64| {
        let target = card.child(10 + slot_idx).child(1);
        let slot = slots
            .iter()
            .find(|s| s.key == target)
            .unwrap_or_else(|| panic!("missing icon slot {slot_idx}"));
        kernel
            .committed_icon_source(session.scopes.overlay, slot)
            .unwrap_or_else(|| panic!("missing icon source for slot {slot_idx}"))
    };

    // Match any IconVariant because parallel theme tests share ACTIVE_ICON_VARIANT.
    let assert_themed = |slot_idx: u64, label: &str, kind: EntryKind, generic: KodeIcon| {
        let src = icon_at(slot_idx);
        let expected = classify_entry_icon(label, kind);
        let matched = crate::icons::palette::IconVariant::ALL
            .into_iter()
            .any(|variant| src == icon_theme.icon_source_for(expected, variant));
        assert!(matched, "{label} must use themed {expected:?} icon, got {src:?}");
        assert_ne!(src, generic.source(), "{label} must not emit generic icon");
    };
    assert_themed(0, "sub_pkg", EntryKind::FolderCollapsed, KodeIcon::Folder);
    assert_themed(1, "demo.rs", EntryKind::File, KodeIcon::File);

    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn breadcrumb_popup_selected_row_uses_wcag_blue_selection_in_dark_and_light() {
    use crate::workbench_app::chrome::layout::docks::DARK_EXPLORER_SELECTED_BG;
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::theme::UiTheme;
    use kpui::prelude::NodeKey;
    use kpui::types::StateMask;

    let (dir, mut session, wake_seen) = open_popup_session("popup-blue-sel");
    wake_seen.store(false, Ordering::Release);
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::BreadcrumbClick(2)));
    let _ = session.runtime.run_until_close();

    for theme in [UiTheme::Dark, UiTheme::Light] {
        let _ = session.dispatch_message(WorkbenchMsg::SetTheme(theme));
        let _ = session.runtime.rebuild_frame();
        let selected_idx = {
            let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
            st.0.shell.breadcrumb_dropdown.selected as u64
        };
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or_else(|| panic!("missing overlay scope slots"));
        let card = NodeKey::from_str("kode/overlay/breadcrumb_popup/card");
        let row_key = card.child(10 + selected_idx);
        let sel_row = slots
            .iter()
            .find(|s| s.key == row_key)
            .unwrap_or_else(|| panic!("missing selected row slot"));
        let sel_label = slots
            .iter()
            .find(|s| s.key == row_key.child(2))
            .unwrap_or_else(|| panic!("missing selected label slot"));

        let palette = crate::workbench_app::theme::palette_for_preset(theme.preset());
        let table = session.runtime.style_table();
        let row_paint = table
            .resolve(sel_row.style, StateMask::NONE, &palette)
            .unwrap_or_else(|e| panic!("resolve row: {e:?}"));
        let label_paint = table
            .resolve(sel_label.style, StateMask::NONE, &palette)
            .unwrap_or_else(|e| panic!("resolve label: {e:?}"));
        let bg = row_paint.background();
        let fg = label_paint.foreground();

        match theme {
            UiTheme::Dark => {
                assert_eq!(bg, DARK_EXPLORER_SELECTED_BG, "Dark popup selection must be #2E436E");
                assert_eq!(fg, kpui::types::Color::WHITE, "Dark popup selected text must be white");
            }
            UiTheme::Light => {
                let [r, g, b, _] = bg.to_rgba8_premul();
                assert!(b > r && b > g, "Light popup selection must be blue: ({r},{g},{b})");
                assert_eq!(fg, theme.colors().text_body, "Light popup selected text must be dark ink");
            }
        }
        let ratio = wcag_contrast(fg, bg);
        assert!(
            ratio >= 4.5,
            "{theme:?} selected label contrast {ratio:.2}:1 must meet WCAG AA >= 4.5:1"
        );
    }

    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

