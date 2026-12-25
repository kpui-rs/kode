// @author kongweiguang
#![deny(unsafe_code)]

//! Geometry, right-edge clearance, multiline height cap, and counter tests for `find_card`.

use kode_editor::find::{FindStatus, MatchSpan};

use super::{
    FIND_CARD_DEFAULT_W, FIND_CARD_EXPANDED_H, FIND_CARD_MIN_W, FIND_CARD_RIGHT_CLEARANCE_PX,
    FIND_CARD_SINGLE_H, FIND_CARD_TOP_PX, FIND_INPUT_MAX_H, FindCardGeometry, FindCardState,
};

#[test]
fn geometry_clears_scrollbar_by_20px_at_1280x820_and_narrows_at_500x400() {
    let wide = FindCardGeometry::compute(1280.0, false, 1, 1);
    assert_eq!(wide.width, FIND_CARD_DEFAULT_W);
    assert_eq!(wide.height, FIND_CARD_SINGLE_H);
    assert_eq!(wide.y, FIND_CARD_TOP_PX);
    assert_eq!(wide.right_clearance, 20.0);
    assert!(((1280.0 - (wide.x + wide.width)) - FIND_CARD_RIGHT_CLEARANCE_PX).abs() < 1e-4);

    let narrow = FindCardGeometry::compute(500.0, true, 1, 1);
    assert_eq!(narrow.width, 500.0 - 28.0);
    assert_eq!(narrow.height, FIND_CARD_EXPANDED_H);
    assert!(((500.0 - (narrow.x + narrow.width)) - 20.0).abs() < 1e-4);

    let tiny = FindCardGeometry::compute(200.0, false, 1, 1);
    assert_eq!(tiny.width, FIND_CARD_MIN_W);

    let multi = FindCardGeometry::compute(1280.0, true, 12, 10);
    assert_eq!(multi.query_input_h, FIND_INPUT_MAX_H);
    assert_eq!(multi.replace_input_h, FIND_INPUT_MAX_H);
}

#[test]
fn card_state_uses_real_multiline_inputs_and_tnum_counters() {
    let mut state = FindCardState::new();
    assert_eq!(state.query_input.min_height_px(), 24.0);
    assert_eq!(state.replace_input.min_height_px(), 24.0);

    state.find.begin_generation(1);
    assert_eq!(state.find.status, FindStatus::Scanning);
    assert_eq!(state.find.counter_label(), "0 / 0+");

    state.find.set_matches(vec![MatchSpan::new(0, 3), MatchSpan::new(10, 13)], 2);
    assert_eq!(state.find.counter_label(), "1 / 2");

    state.find.regex_error = Some("unclosed group".to_string());
    assert_eq!(state.find.counter_label(), "0 / 0");

    state.find.card_overlaps_active_match = true;
    assert!((state.opacity() - 0.35).abs() < 1e-4);
}
