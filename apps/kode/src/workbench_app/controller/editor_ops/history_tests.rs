// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for `DocumentUndoState` provisional undo and `amend_last_transaction` folding.

use super::*;

fn mk_buf(text: &str) -> kode_buffer::TextBuffer {
    kode_buffer::TextBuffer::new_with_id(text, kode_buffer::DocumentId::new(1))
        .unwrap_or_else(|e| panic!("buffer build failed: {e}"))
}

#[test]
fn provisional_begin_rollback_and_commit_restore_text_and_history() {
    let mut buf = mk_buf("fn demo() {}\n");
    let mut undo = DocumentUndoState::default();
    undo.begin_provisional();
    assert!(undo.in_provisional());
    let tx = kode_buffer::EditTransaction::single(
        buf.revision(),
        ByteOffset(3),
        ByteOffset(7),
        "renamed",
    );
    undo.apply_external_transaction(&mut buf, tx)
        .unwrap_or_else(|e| panic!("apply failed: {e}"));
    assert_eq!(buf.read_text().as_deref(), Ok("fn renamed() {}\n"));
    assert!(
        undo.rollback_provisional(&mut buf)
            .unwrap_or_else(|e| panic!("rollback failed: {e}"))
    );
    assert!(!undo.in_provisional());
    assert_eq!(buf.read_text().as_deref(), Ok("fn demo() {}\n"));
    assert_eq!(undo.tree.undo_depth(), 0);

    undo.begin_provisional();
    let tx2 = kode_buffer::EditTransaction::single(
        buf.revision(),
        ByteOffset(3),
        ByteOffset(7),
        "saved_name",
    );
    undo.apply_external_transaction(&mut buf, tx2)
        .unwrap_or_else(|e| panic!("apply2 failed: {e}"));
    undo.commit_provisional();
    assert!(!undo.in_provisional());
    assert_eq!(buf.read_text().as_deref(), Ok("fn saved_name() {}\n"));
    assert_eq!(undo.tree.undo_depth(), 1);
}

#[test]
fn apply_and_amend_folds_auto_import_into_single_undo_step() {
    let src = "fn main() {\n    add\n}\n";
    let mut buf = mk_buf(src);
    let mut undo = DocumentUndoState::default();
    let primary = kode_buffer::EditTransaction::single(
        buf.revision(),
        ByteOffset(16),
        ByteOffset(19),
        "add(1, 2)",
    );
    let import = vec![HistoryEdit::new(
        ByteOffset(0),
        ByteOffset(0),
        "use math::add;\n",
    )];
    let _ = undo
        .apply_and_amend_transaction(&mut buf, primary, vec![import])
        .unwrap_or_else(|e| panic!("apply_and_amend failed: {e}"));
    assert_eq!(
        buf.read_text().as_deref(),
        Ok("use math::add;\nfn main() {\n    add(1, 2)\n}\n")
    );
    assert_eq!(undo.tree.undo_depth(), 1);
    assert!(undo.tree.undo(&mut buf).unwrap_or_else(|e| panic!("undo failed: {e}")));
    assert_eq!(buf.read_text().as_deref(), Ok(src));
}
