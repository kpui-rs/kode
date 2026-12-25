// @author kongweiguang
#![cfg(test)]

//! Unit tests for Wave 9 hover dwell fencing, nav history, and atomic completion transactions.

use std::time::{Duration, Instant};

use serde_json::json;

use super::w9_intelligence::sample_diagnostics;
use crate::{
    CompletionEditItem, CompletionEditMode, CompletionPopupState, CompletionSuppressed,
    DEFAULT_NAV_HISTORY_CAP, HOVER_DWELL_DURATION, HoverBlock, HoverDwellKey, HoverDwellTracker,
    NavHistory, NavLocation, PositionCodec, PositionEncodingKind, TextEdit, Utf8Position,
    Utf8Range, decode_completion_edit_items, diagnostics_at_position, format_hover_card,
    plan_completion_transaction,
};

#[test]
fn hover_dwell_500ms_and_card_formatting_fence_stale_targets() {
    let mut tracker = HoverDwellTracker::new(HOVER_DWELL_DURATION);
    let t0 = Instant::now();
    let k1 = HoverDwellKey {
        view_id: 1,
        doc_rev: 1,
        byte_offset: 10,
    };
    let g1 = tracker.pointer_moved(k1, t0);
    assert!(tracker.poll_due(t0 + Duration::from_millis(499)).is_none());
    let trigger = tracker.poll_due(t0 + Duration::from_millis(500));
    assert_eq!(trigger.map(|t| (t.key, t.generation)), Some((k1, g1)));
    assert!(tracker.poll_due(t0 + Duration::from_millis(900)).is_none());
    assert!(tracker.accept_result(k1, g1));

    let k2 = HoverDwellKey {
        view_id: 1,
        doc_rev: 2,
        byte_offset: 10,
    };
    let g2 = tracker.pointer_moved(k2, t0 + Duration::from_millis(600));
    assert_ne!(g1, g2);
    assert!(!tracker.accept_result(k1, g1));
    assert!(tracker.poll_due(t0 + Duration::from_millis(1099)).is_none());
    assert!(tracker.poll_due(t0 + Duration::from_millis(1100)).is_some());

    let source = "fn greet() {}\n";
    let diags = sample_diagnostics(
        source,
        vec![json!({
            "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 8 } },
            "severity": 1,
            "code": "E0425",
            "message": "cannot find value"
        })],
    );
    let hover = crate::features::decode::hover_result(
        &json!({
            "contents": {
                "kind": "markdown",
                "value": "```rust\nfn greet()\n```\nPrints a greeting."
            }
        }),
        source,
        PositionCodec::new(PositionEncodingKind::Utf8),
    )
    .ok();
    let hits = diagnostics_at_position(&diags, 0, 3);
    let blocks = format_hover_card(hover.as_ref(), &hits)
        .map(|c| c.blocks)
        .unwrap_or_default();
    assert_eq!(blocks.len(), 3);
    assert!(matches!(
        blocks[0],
        HoverBlock::DiagnosticBanner { is_error: true, .. }
    ));
    assert!(matches!(
        blocks[1],
        HoverBlock::CodeBlock {
            language: Some(ref lang),
            ref code,
        } if lang == "rust" && code == "fn greet()"
    ));
    assert!(matches!(blocks[2], HoverBlock::TextLine(ref line) if line == "Prints a greeting."));
}

#[test]
fn nav_history_deduplicates_truncates_forward_and_caps_depth() {
    let mut history = NavHistory::new(DEFAULT_NAV_HISTORY_CAP);
    let a = NavLocation::new("src/a.rs", 1, 1);
    let b = NavLocation::new("src\\b.rs", 10, 4);
    let c = NavLocation::new("src/c.rs", 20, 2);

    assert_eq!(history.record_and_jump(a.clone(), a.clone()), a);
    assert!(!history.can_go_back());

    history.record_and_jump(a, b.clone());
    history.record_and_jump(b.clone(), c.clone());
    assert_eq!(history.back_len(), 2);

    assert_eq!(history.navigate_back(c.clone()), Some(b.clone()));
    assert_eq!(history.forward_len(), 1);
    assert_eq!(history.navigate_forward(b.clone()), Some(c.clone()));
    assert_eq!(history.forward_len(), 0);

    let _ = history.navigate_back(c);
    assert_eq!(history.forward_len(), 1);
    history.record_and_jump(b, NavLocation::new("src/d.rs", 5, 1));
    assert_eq!(history.forward_len(), 0);

    let mut capped = NavHistory::default();
    for i in 0..80_u64 {
        capped.record_and_jump(
            NavLocation::new("src/main.rs", i + 1, 1),
            NavLocation::new("src/main.rs", i + 2, 1),
        );
    }
    assert_eq!(capped.back_len(), DEFAULT_NAV_HISTORY_CAP);
}

#[test]
fn atomic_completion_applies_primary_and_additional_edits_and_enforces_ime_and_overlaps() {
    let source = "fn main() {\n    let m = HashM\n}\n";
    let codec = PositionCodec::new(PositionEncodingKind::Utf8);
    let payload = json!({
        "items": [{
            "label": "HashMap",
            "kind": 7,
            "detail": "use std::collections::HashMap;",
            "textEdit": {
                "range": { "start": { "line": 1, "character": 12 }, "end": { "line": 1, "character": 17 } },
                "newText": "HashMap::new();"
            },
            "additionalTextEdits": [{
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                "newText": "use std::collections::HashMap;\n"
            }]
        }]
    });
    let items = decode_completion_edit_items(&payload, source, codec).unwrap_or_default();
    assert_eq!(items.len(), 1);

    let mut popup = CompletionPopupState::new();
    assert_eq!(
        popup.open(3, items.clone(), true),
        Err(CompletionSuppressed::ImeComposing)
    );
    assert!(!popup.is_open());

    assert_eq!(popup.open(3, items, false), Ok(()));
    assert_eq!(
        popup.accept_selected(source, 3, true, CompletionEditMode::Insert),
        Err(CompletionSuppressed::ImeComposing)
    );
    assert!(popup.is_open());

    assert_eq!(
        popup.accept_selected(source, 4, false, CompletionEditMode::Insert),
        Err(CompletionSuppressed::VersionMismatch {
            expected: 3,
            actual: 4,
        })
    );
    assert!(popup.is_open());

    let tx = popup
        .accept_selected(source, 3, false, CompletionEditMode::Insert)
        .unwrap_or_else(|err| panic!("expected atomic commit: {err:?}"));
    assert!(!popup.is_open());
    assert_eq!(tx.edits.len(), 2);
    assert_eq!(
        tx.result_text,
        "use std::collections::HashMap;\nfn main() {\n    let m = HashMap::new();\n}\n"
    );

    let r1 = Utf8Range::new(Utf8Position::new(1, 12), Utf8Position::new(1, 17))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let r2 = Utf8Range::new(Utf8Position::new(1, 15), Utf8Position::new(1, 17))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let overlapping = CompletionEditItem::with_primary_edit("bad", TextEdit::new(r1, "A"))
        .with_additional_edits(vec![TextEdit::new(r2, "B")]);
    assert_eq!(
        plan_completion_transaction(
            source,
            1,
            1,
            false,
            &overlapping,
            CompletionEditMode::Insert
        ),
        Err(CompletionSuppressed::OverlappingEdits)
    );
}
