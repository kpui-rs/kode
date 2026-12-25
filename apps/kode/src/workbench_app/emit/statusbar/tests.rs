// @author kongweiguang
#![deny(unsafe_code)]

//! Section 7.1 deterministic regression tests for WP-C4 statusbar, breadcrumbs, and inline IME.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;
use kpui::types::ImeComposition;

use super::breadcrumbs::{
    BreadcrumbDropdownEntry, BreadcrumbDropdownState, CollapsedSegment,
    collapse_breadcrumb_segments, parse_breadcrumb_segments,
};
use crate::workbench_app::controller::fs_helpers::list_dir_entries_sync;
use super::types::{
    BreadcrumbSegment, LspBadgeState, SegmentKind, StatusSnapshot, compute_statusbar_layout,
};
use crate::workbench_app::input::ime::{
    ImeClauseKind, clear_ime_state, ime_preedit_spans, ime_should_consume_key, try_handle_ime_event,
};
use crate::workbench_app::shell_state::statusbar_prefs::DEFAULT_CODE_FONT_SIZE_PX;
use crate::workbench_app::shell_state::{
    SettingsState, StatusItemId, StatusbarVisibility, code_font_line_height_px,
    next_code_font_quick_cycle,
};

fn sample_snapshot(line: u64, col: u64, font_size: u8) -> StatusSnapshot {
    StatusSnapshot {
        errors: 0,
        warnings: 1,
        breadcrumbs: parse_breadcrumb_segments("apps/kode/src/workbench_app/emit/statusbar.rs", &[]),
        selection_summary: None,
        cursor_line: line,
        cursor_col: col,
        indent_label: "Spaces: 4".to_owned(),
        eol: "LF",
        encoding: "UTF-8",
        language: "Rust",
        code_font_size_px: font_size,
        lsp_state: LspBadgeState::Ready,
        notice: None,
        has_active_document: true,
    }
}

#[test]
fn status_item_enum_contains_zero_branch_worktree_or_dock_toggle_variants() {
    for item in StatusItemId::ALL {
        let lower = item.label().to_ascii_lowercase();
        assert!(!lower.contains("branch"), "forbidden branch item: {lower}");
        assert!(!lower.contains("worktree"), "forbidden worktree item: {lower}");
        assert!(!lower.contains("dock"), "forbidden dock toggle item: {lower}");
        assert!(!lower.contains("collapse"), "forbidden collapse item: {lower}");
    }
}

#[test]
fn cursor_movement_causes_zero_horizontal_jitter_across_all_right_pills() {
    let vis = StatusbarVisibility::all_visible();
    let baseline = compute_statusbar_layout(1280.0, vis, &sample_snapshot(1, 1, 16));
    for (line, col) in [(9, 9), (100, 50), (12_345, 88)] {
        let layout = compute_statusbar_layout(1280.0, vis, &sample_snapshot(line, col, 16));
        assert_eq!(layout.right_pills.len(), baseline.right_pills.len());
        for (a, b) in baseline.right_pills.iter().zip(layout.right_pills.iter()) {
            assert_eq!(a.item, b.item);
            assert!(
                (a.origin_x - b.origin_x).abs() < f32::EPSILON,
                "horizontal jitter detected on {:?}: {} vs {}",
                a.item,
                a.origin_x,
                b.origin_x
            );
        }
    }
}

#[test]
fn code_font_size_quick_cycle_and_line_height_presets_match_v5_spec() {
    let mut size = DEFAULT_CODE_FONT_SIZE_PX;
    assert_eq!(size, 16);
    assert_eq!(code_font_line_height_px(16), 25);
    assert_eq!(code_font_line_height_px(14), 22);
    assert_eq!(code_font_line_height_px(15), 23);
    assert_eq!(code_font_line_height_px(17), 26);
    assert_eq!(code_font_line_height_px(18), 28);

    let mut seen = Vec::new();
    for _ in 0..5 {
        size = next_code_font_quick_cycle(size);
        seen.push(size);
    }
    assert_eq!(seen, vec![17, 18, 14, 15, 16]);
}

#[test]
fn progressive_collapse_preserves_diagnostics_and_cursor_at_420px_and_persists_visibility() {
    let vis = StatusbarVisibility::all_visible();
    let narrow = compute_statusbar_layout(420.0, vis, &sample_snapshot(12, 4, 16));
    assert!(narrow.show_diagnostics);
    assert!(
        narrow
            .right_pills
            .iter()
            .any(|pill| pill.item == StatusItemId::CursorPos)
    );
    assert!(!narrow.dropped_items.is_empty());

    let mut hidden_vis = StatusbarVisibility::all_visible();
    assert!(!hidden_vis.toggle(StatusItemId::Eol));
    assert!(!hidden_vis.is_visible(StatusItemId::Eol));
    // Pinned items cannot be hidden.
    assert!(hidden_vis.toggle(StatusItemId::Diagnostics));
    assert!(hidden_vis.toggle(StatusItemId::CursorPos));

    let mut settings = SettingsState::default();
    let bits = hidden_vis.hidden_bits();
    settings
        .apply_jsonc_update("workbench.statusBar.hidden", &bits.to_string())
        .unwrap_or_else(|e| panic!("persist hidden bits failed: {e}"));
    let parsed = kode_core::workbench::JsoncParser
        .parse(&settings.jsonc_source)
        .unwrap_or_else(|e| panic!("parse jsonc failed: {e}"));
    let hydrated =
        crate::workbench_app::shell_state::statusbar_prefs::hydrate_statusbar_visibility(&parsed);
    assert!(!hydrated.is_visible(StatusItemId::Eol));
    assert!(hydrated.is_visible(StatusItemId::Encoding));
}

#[test]
fn breadcrumbs_collapse_middle_dirs_and_reject_stale_dir_gen_responses() {
    let symbols = vec![BreadcrumbSegment {
        label: "fn emit()".to_owned(),
        kind: SegmentKind::Symbol { line: 30, col: 1 },
        icon: kpui::prelude::IconId::File,
    }];
    let segments = parse_breadcrumb_segments("apps/kode/src/workbench_app/emit/statusbar.rs", &symbols);
    let collapsed = collapse_breadcrumb_segments(&segments, 180.0);
    assert!(
        collapsed
            .iter()
            .any(|entry| matches!(entry, CollapsedSegment::Ellipsis { .. }))
    );
    assert!(
        collapsed
            .iter()
            .any(|entry| matches!(entry, CollapsedSegment::Item { segment, .. } if segment.label == "statusbar.rs"))
    );
    assert!(
        collapsed
            .iter()
            .any(|entry| matches!(entry, CollapsedSegment::Item { segment, .. } if segment.label == "fn emit()"))
    );

    let mut dropdown = BreadcrumbDropdownState::default();
    let (gen_a, cancel_a) = dropdown.begin_load(0, PathBuf::from("dir_a"));
    let (gen_b, _cancel_b) = dropdown.begin_load(1, PathBuf::from("dir_b"));
    assert!(cancel_a.load(Ordering::Acquire));
    assert_ne!(gen_a, gen_b);

    let b_entries = vec![BreadcrumbDropdownEntry {
        label: "b.rs".to_owned(),
        path: PathBuf::from("dir_b/b.rs"),
        is_dir: false,
        line: None,
    }];
    assert!(dropdown.apply_load_result(gen_b, Ok(b_entries.clone())));
    let stale_a = vec![BreadcrumbDropdownEntry {
        label: "a.rs".to_owned(),
        path: PathBuf::from("dir_a/a.rs"),
        is_dir: false,
        line: None,
    }];
    assert!(!dropdown.apply_load_result(gen_a, Ok(stale_a)));
    assert_eq!(dropdown.entries, b_entries);

    let dir = std::env::temp_dir().join(format!("kode-c4-crumb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("z_dir"));
    let _ = std::fs::write(dir.join("a_file.rs"), "");
    let listed = list_dir_entries_sync(&dir, &AtomicBool::new(false))
        .unwrap_or_else(|e| panic!("list dir failed: {e}"));
    assert!(listed[0].is_dir);
    assert_eq!(listed[0].label, "z_dir");
    assert_eq!(listed[1].label, "a_file.rs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn inline_ime_composition_routes_clauses_blocks_shortcuts_and_keeps_undo_clean() {
    let dir = std::env::temp_dir().join(format!("kode-c4-ime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("workbench init failed: {e}")),
    ));
    let before_text = controller.borrow_mut().view().editor_lines;
    let mut state = crate::workbench_app::messages::WorkbenchState::new(
        std::rc::Rc::clone(&controller),
        WindowId::from_raw((1_u64 << 32) | 1),
    );
    let comp = ImeComposition::new(
        "nihao".to_owned(),
        2..5,
        vec![
            (0..2, ImeComposition::ATTR_CONVERTED),
            (2..5, ImeComposition::ATTR_TARGET_NOTCONVERTED),
        ],
    );
    let event = PlatformEvent::ImeCompositionUpdate {
        window: state.window_id,
        state: comp.clone(),
    };
    assert_eq!(try_handle_ime_event(&mut state, None, &event), Some(true));
    assert!(state.ime_composing);
    assert_eq!(state.ime_composition.as_ref(), Some(&comp));

    let spans = ime_preedit_spans(&comp);
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0].kind, ImeClauseKind::Converted);
    assert_eq!(spans[0].text, "ni");
    assert_eq!(spans[1].kind, ImeClauseKind::Target);
    assert_eq!(spans[1].text, "hao");

    // IME guard blocks Escape, Ctrl+Z, and Ctrl+S during active composition.
    assert!(ime_should_consume_key(&state, 0x1B, 0));
    assert!(ime_should_consume_key(&state, 0x5A, 2));
    assert!(ime_should_consume_key(&state, 0x53, 2));
    assert!(!ime_should_consume_key(&state, 0x41, 2));

    // Document bytes stay completely untouched during preedit updates.
    assert_eq!(controller.borrow_mut().view().editor_lines, before_text);
    assert!(!controller.borrow_mut().undo_active().unwrap_or(true));

    // Clearing on blur removes transient composition cleanly.
    clear_ime_state(&mut state, None);
    assert!(!state.ime_composing);
    assert_eq!(state.ime_composition, None);
    let _ = std::fs::remove_dir_all(&dir);
}
