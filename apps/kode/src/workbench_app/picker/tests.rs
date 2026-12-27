// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic WP-F4 tests: zero-IO 64 MiB open, rollback, Double Shift IME, recorder, Esc stack.

use std::time::Instant;

use super::{
    DOUBLE_SHIFT_MAX_GAP_MS, DoubleShiftDetector, EscContext, EscLayer, KeyChordRecorderState,
    KeymapPreset, PICKER_BAR_H_PX, PICKER_ROW_H_PX, PICKER_TOP_OFFSET_PX, PICKER_TWO_LINE_ROW_H_PX,
    PickerDismissOutcome, PickerMode, PickerState, PresetSwitchDecision, PreviewRollbackGuard,
    RECORDER_MODAL_W_PX, RecordedBinding, UserKeymapFile, detect_binding_conflict,
    fuzzy_score_path, parse_go_to_target, picker_width_for, resolve_esc_target,
};

#[test]
fn picker_geometry_and_64mb_zero_io_open_under_2ms() {
    assert_eq!(picker_width_for(1_280.0), 560.0);
    assert_eq!(picker_width_for(500.0), 468.0);
    assert_eq!(PICKER_BAR_H_PX, 36.0);
    assert_eq!(PICKER_ROW_H_PX, 24.0);
    assert_eq!(PICKER_TWO_LINE_ROW_H_PX, 38.0);
    assert_eq!(super::PICKER_PAD_PX, 6.0);
    assert_eq!(super::PICKER_RADIUS_BAR_PX, 10.0);
    assert_eq!(super::PICKER_MAX_VISIBLE_ROWS, 12);
    assert_eq!(super::key_recorder::CHORD_TIMEOUT_MS, 1_500);
    assert_eq!(PICKER_TOP_OFFSET_PX, 58.0);
    assert_eq!(PickerMode::RecentLocations.row_height_px(), 38.0);
    assert_eq!(PickerMode::FindAction.row_height_px(), 24.0);
    assert!(!PickerMode::RecentFiles.placeholder().is_empty());
    assert!(!PickerMode::Bookmarks.placeholder().is_empty());
    assert!(!PickerMode::RecentNotices.placeholder().is_empty());
    assert_eq!(RECORDER_MODAL_W_PX, 380.0);

    // Simulate opening Picker while a 64 MiB (1.5M-line) document is active — strictly zero read_text().
    let mut state = PickerState::default();
    let started = Instant::now();
    state.open_zero_io(
        PickerMode::SearchEverywhere,
        1_500_000,
        Some(PreviewRollbackGuard {
            tab_id: 7,
            orig_line: 10,
            orig_col: 5,
            orig_scroll_line: 1.0,
            orig_selection: None,
        }),
    );
    assert!(started.elapsed().as_millis() < 2);
    assert!(state.open);
    assert_eq!(state.active_line_count, 1_500_000);
    state.rows.push(super::PickerRow {
        id: 1,
        title: "Save".to_owned(),
        subtitle: "File".to_owned(),
        badge: None,
        keycap: Some("Ctrl+S".to_owned()),
        allows_rebind_gear: true,
    });
    state.open_inline_recorder("file.save".to_owned(), "Ctrl+S".to_owned());
    assert!(state.recorder.active);
    assert!(state.remove_selected_row().is_some());
    assert!(state.rows.is_empty());
}

#[test]
fn eight_mode_prefix_routing_and_full_width_ime_prefixes() {
    let mut state = PickerState::default();
    state.set_query(">save".to_owned());
    assert_eq!(state.mode, PickerMode::FindAction);
    assert_eq!(PickerMode::strip_prefix(&state.query), "save");

    state.set_query("\u{ff1e}format".to_owned());
    assert_eq!(state.mode, PickerMode::FindAction);
    assert_eq!(PickerMode::strip_prefix(&state.query), "format");

    state.set_query("@main".to_owned());
    assert_eq!(state.mode, PickerMode::FileStructure);

    state.set_query("#Workbench".to_owned());
    assert_eq!(state.mode, PickerMode::WorkspaceSymbol);

    state.set_query("\u{ff1a}250:8".to_owned());
    assert_eq!(state.mode, PickerMode::GoToLine);
    assert_eq!(
        parse_go_to_target("250:8", 10, 1_000),
        Some(super::LineJumpTarget {
            line: 250,
            col: 8,
            clamped: false,
        })
    );
    assert_eq!(
        parse_go_to_target("+20", 100, 1_000).map(|t| t.line),
        Some(120)
    );
    assert_eq!(
        parse_go_to_target("-15", 100, 1_000).map(|t| t.line),
        Some(85)
    );
}

#[test]
fn go_to_line_live_preview_rollback_and_commit_origin() {
    let mut state = PickerState::default();
    let origin = PreviewRollbackGuard {
        tab_id: 1,
        orig_line: 10,
        orig_col: 5,
        orig_scroll_line: 1.0,
        orig_selection: Some((100, 108)),
    };
    state.open_zero_io(PickerMode::GoToLine, 500, Some(origin.clone()));
    state.set_query(":250".to_owned());
    let target = state.live_line_target();
    assert_eq!(target.map(|t| t.line), Some(250));

    // Esc restores exact original caret, scroll line, and selection.
    let rollback = state.dismiss_with_rollback();
    assert_eq!(rollback, PickerDismissOutcome::RolledBack(Some(origin.clone())));
    assert!(!state.open);

    // Enter commits jump and yields origin for NavHistory push.
    state.open_zero_io(PickerMode::GoToLine, 500, Some(origin.clone()));
    state.set_query(":250".to_owned());
    let committed = state.accept_and_commit();
    assert_eq!(
        committed,
        PickerDismissOutcome::Committed {
            nav_origin: Some(origin),
        }
    );
}

#[test]
fn double_shift_ime_suppression_interleaved_key_and_timeout() {
    assert_eq!(DOUBLE_SHIFT_MAX_GAP_MS, 400);
    let mut det = DoubleShiftDetector::new();

    // Clean double tap within 400ms triggers Search Everywhere.
    det.on_shift_down(100, false);
    assert!(!det.on_shift_up(140, false));
    det.on_shift_down(250, false);
    assert!(det.on_shift_up(290, false));

    // IME composing suppresses cleanly.
    det.on_shift_down(1_000, true);
    assert!(!det.on_shift_up(1_040, true));
    det.on_shift_down(1_120, true);
    assert!(!det.on_shift_up(1_160, true));

    // Shift + letter 'A' + Shift does NOT trigger.
    det.on_shift_down(2_000, false);
    det.on_other_key_or_mouse();
    assert!(!det.on_shift_up(2_080, false));
    det.on_shift_down(2_150, false);
    assert!(!det.on_shift_up(2_190, false));

    // Gap > 400ms does NOT trigger.
    det.on_shift_down(3_000, false);
    assert!(!det.on_shift_up(3_040, false));
    det.on_shift_down(3_600, false);
    assert!(!det.on_shift_up(3_640, false));
}

#[test]
fn esc_priority_stack_matches_frozen_order() {
    let mut ctx = EscContext {
        ime_composing: true,
        recording_key_chord: true,
        menu_modal_or_tooltip_open: true,
        picker_open: true,
        find_or_ex_open: true,
        has_multi_cursors: true,
        vim_insert_mode: true,
        active_tool_window_focused: true,
    };
    assert_eq!(resolve_esc_target(&ctx), Some(EscLayer::Ime));
    ctx.ime_composing = false;
    assert_eq!(resolve_esc_target(&ctx), Some(EscLayer::KeyChordRecorder));
    ctx.recording_key_chord = false;
    assert_eq!(resolve_esc_target(&ctx), Some(EscLayer::ActiveOverlay));
    ctx.menu_modal_or_tooltip_open = false;
    assert_eq!(resolve_esc_target(&ctx), Some(EscLayer::Picker));
    ctx.picker_open = false;
    assert_eq!(resolve_esc_target(&ctx), Some(EscLayer::FindOrEx));
    ctx.find_or_ex_open = false;
    assert_eq!(resolve_esc_target(&ctx), Some(EscLayer::MultiCursor));
    ctx.has_multi_cursors = false;
    assert_eq!(resolve_esc_target(&ctx), Some(EscLayer::VimInsert));
    ctx.vim_insert_mode = false;
    assert_eq!(resolve_esc_target(&ctx), Some(EscLayer::ActiveToolWindow));
    ctx.active_tool_window_focused = false;
    assert_eq!(resolve_esc_target(&ctx), None);
}

#[test]
fn key_chord_recorder_conflict_detection_and_keymap_json_roundtrip() {
    let existing = vec![RecordedBinding {
        action_id: "editor.duplicateLine".to_owned(),
        chord: "Ctrl+D".to_owned(),
        when: "editorTextFocus".to_owned(),
    }];
    assert_eq!(
        detect_binding_conflict("Ctrl+D", "editorTextFocus", "other.cmd", &existing),
        Some("editor.duplicateLine")
    );
    assert_eq!(
        detect_binding_conflict("Ctrl+D", "gitLogFocus", "git.showDiff", &existing),
        None
    );

    let mut rec = KeyChordRecorderState::default();
    rec.begin("workbench.custom".to_owned(), String::new());
    rec.capture_stroke("Ctrl+D".to_owned(), &existing, "editorTextFocus");
    assert!(rec.conflict_warning.is_some());
    rec.capture_stroke("Ctrl+K".to_owned(), &existing, "editorTextFocus");
    assert_eq!(rec.chord_string(), "Ctrl+D Ctrl+K");
    assert!(rec.conflict_warning.is_none());
    let recorded = rec
        .confirm("editorTextFocus")
        .unwrap_or_else(|| panic!("expected recorded binding"));

    let mut file = UserKeymapFile::default();
    assert_eq!(file.preset, KeymapPreset::IntelliJIdea);
    assert_eq!(file.preset.id(), "intellij-idea");
    file.upsert_override(recorded);

    let dir = std::env::temp_dir().join(format!("kode-wp-f4-keymap-{}", std::process::id()));
    let path = dir.join("keymap.json");
    file.save_atomic(&path)
        .unwrap_or_else(|e| panic!("save failed: {e}"));
    let loaded = UserKeymapFile::load_or_default(&path);
    assert_eq!(loaded, file);

    let mut switched = loaded;
    switched.switch_preset(KeymapPreset::VsCode, PresetSwitchDecision::KeepOverrides);
    assert_eq!(switched.preset, KeymapPreset::VsCode);
    assert_eq!(switched.overrides.len(), 1);
    switched.switch_preset(KeymapPreset::Eclipse, PresetSwitchDecision::ResetOverrides);
    assert!(switched.overrides.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fuzzy_path_scorer_prioritizes_open_tabs_and_exact_basenames() {
    let open_exact = fuzzy_score_path("main", "src/main.rs", true, 20).unwrap_or(0);
    let closed_deep = fuzzy_score_path("main", "a/b/c/d/my_main_helper.rs", false, 0).unwrap_or(0);
    assert!(open_exact > closed_deep);
}
