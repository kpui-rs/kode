// @author kongweiguang

//! Multi-cursor edit transactions and Chinese IME `TextSession` lifecycle tests.

use kode_buffer::{CursorSelection, DocumentRevision, Edit, EditTransaction, TextBuffer};
use kpui::text::session::{ImeCancelPolicy, ImeSessionId, Selection, TextSession};
use kpui::types::{Point, Px, Rect};

/// Applies one non-overlapping transaction for one hundred validated cursors.
#[test]
fn one_hundred_cursors_commit_through_selection_set_and_edit_transaction() {
    let source = (0..100).map(|_| "x").collect::<Vec<_>>().join("\n");
    let mut buffer = TextBuffer::new(&source).unwrap();
    let selections = (0..100)
        .map(|line| CursorSelection::caret(buffer.line_to_offset(line).unwrap()))
        .collect::<Vec<_>>();
    let selection_set = buffer.selection_set(selections.clone()).unwrap();
    assert_eq!(selection_set.selections().len(), 100);
    let edits = selections
        .iter()
        .map(|selection| Edit::new(selection.head(), selection.head(), "中文"))
        .collect();
    let transaction = EditTransaction::new(buffer.revision(), edits, Some(selection_set), None);
    buffer.apply_transaction(&transaction).unwrap();
    let committed = buffer.read_text().unwrap();
    assert_eq!(committed.matches("中文").count(), 100);
    assert_eq!(committed.lines().count(), 100);
}

/// Exercises cancel, restart, commit, focus policy, stale sessions, and translated IME geometry.
#[test]
fn chinese_ime_composition_cancels_commits_and_rejects_stale_targets() {
    let mut session = TextSession::new("hello");
    session.set_selection(Selection::new(1, 4)).unwrap();
    let session_id = session.session_id();
    session.begin_composition(session_id).unwrap();
    session
        .update_composition(session_id, Some(session.revision()), "中文预编辑", Some(6))
        .unwrap();
    assert!(session.text().contains("中文预编辑"));
    session.cancel_composition(session_id).unwrap();
    assert_eq!(session.text(), "hello");
    assert_eq!(session.selection(), Selection::new(1, 4));

    session.begin_composition(session_id).unwrap();
    session
        .update_composition(session_id, Some(session.revision()), "中文预编辑", Some(6))
        .unwrap();
    session.commit_composition(session_id, "中文").unwrap();
    assert_eq!(session.text(), "h中文o");
    let caret = Rect::from_xywh(24.0, 40.0, 1.0, 20.0);
    let snapshot = session.ime_target_snapshot(caret, caret, Point::new(Px(10.0), Px(20.0)));
    assert!(snapshot.is_valid_finite());
    assert_eq!(snapshot.ime_session_id(), session_id.raw());
    assert_eq!(snapshot.caret_rect().origin.x, Px(34.0));

    let (old_session, next_session) = session.on_focus_lost(ImeCancelPolicy::CancelActive);
    assert_ne!(old_session, next_session);
    assert!(session.begin_composition(old_session).is_err());
}

/// Keeps the IME regression fixture tied to the source revision type rather than an integer alias.
#[test]
fn ime_document_revision_is_explicitly_versioned() {
    assert_eq!(DocumentRevision::INITIAL, DocumentRevision::new(0));
    assert_eq!(ImeSessionId::initial().raw(), 1);
}
