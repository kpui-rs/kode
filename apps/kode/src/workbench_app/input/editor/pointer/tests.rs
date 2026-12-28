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

    // Elapsed-time continuous edge auto-scroll: first step uses the frame interval and every
    // subsequent tick keeps scrolling fractionally without snapping or a hard throttle.
    let up_first = ptr.edge_scroll_delta_px(4000, -8.0, 0.0, 200.0, 20.0);
    assert!(up_first < 0.0);
    let up_next = ptr.edge_scroll_delta_px(4016, -8.0, 0.0, 200.0, 20.0);
    assert!(up_next < 0.0);
    let down = ptr.edge_scroll_delta_px(4032, 210.0, 0.0, 200.0, 20.0);
    assert!(down > 0.0);
    // Inside the viewport no edge scrolling is applied.
    assert_eq!(ptr.edge_scroll_delta_px(4048, 100.0, 0.0, 200.0, 20.0), 0.0);

    assert_eq!(ptr.cancel_on_ime_or_blur(), CaptureRequest::Release);
    assert!(!ptr.is_ime_composing());
    assert!(!ptr.is_dragging());
    assert_eq!(ptr.end_drag(), CaptureRequest::Keep);
}
