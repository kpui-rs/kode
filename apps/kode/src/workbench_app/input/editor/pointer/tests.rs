// @author kongweiguang

//! Unit tests for the editor pointer selection and IME convergence state machine.

use super::*;

#[test]
fn pointer_state_machine_enforces_thresholds_reset_drag_and_ime() {
    let mut ptr = PointerSelectionState::new();
    let origin = Point::new(Px(100.0), Px(200.0));

    assert_eq!(ptr.register_click(1000, origin), EditorClickKind::Single);
    assert_eq!(
        ptr.register_click(1000 + DOUBLE_CLICK_MS, Point::new(Px(103.0), Px(202.0))),
        EditorClickKind::Double
    );
    assert_eq!(
        ptr.register_click(1000 + DOUBLE_CLICK_MS * 2, Point::new(Px(102.0), Px(201.0))),
        EditorClickKind::Triple
    );
    assert_eq!(
        ptr.register_click(1000 + DOUBLE_CLICK_MS * 3, origin),
        EditorClickKind::Single
    );

    // Exceeding timing threshold resets to Single.
    assert_eq!(
        ptr.register_click(2000 + DOUBLE_CLICK_MS * 3 + 1, origin),
        EditorClickKind::Single
    );

    // Exceeding 4px drift resets to Single.
    assert_eq!(
        ptr.register_click(
            2000 + DOUBLE_CLICK_MS * 3 + 100,
            Point::new(Px(105.0), Px(200.0))
        ),
        EditorClickKind::Single
    );

    // Intervening key resets click streak.
    ptr.reset_click_streak();
    assert_eq!(ptr.register_click(3000, origin), EditorClickKind::Single);

    // IME composition start breaks click streak; drag emits Start / Release cleanly.
    ptr.set_ime_composing(true);
    assert!(ptr.is_ime_composing());
    assert_eq!(
        ptr.begin_drag(DragMode::Word, (4, 8)),
        CaptureRequest::Start
    );
    assert!(ptr.is_dragging());
    assert_eq!(ptr.active_drag(), Some((DragMode::Word, (4, 8))));

    // Elapsed-time edge auto-scroll fires immediately, throttles inside interval, then fires again.
    assert_eq!(ptr.edge_scroll_step(4000, 10.0, 0.0, 200.0), -1);
    assert_eq!(ptr.edge_scroll_step(4010, 10.0, 0.0, 200.0), 0);
    assert_eq!(
        ptr.edge_scroll_step(4000 + EDGE_SCROLL_INTERVAL_MS, 10.0, 0.0, 200.0),
        -1
    );
    assert_eq!(ptr.edge_scroll_step(5000, 195.0, 0.0, 200.0), 1);

    assert_eq!(ptr.cancel_on_ime_or_blur(), CaptureRequest::Release);
    assert!(!ptr.is_ime_composing());
    assert!(!ptr.is_dragging());
    assert_eq!(ptr.end_drag(), CaptureRequest::Keep);
}
