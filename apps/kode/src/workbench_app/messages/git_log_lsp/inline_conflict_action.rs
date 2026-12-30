// @author kongweiguang
#![deny(unsafe_code)]

//! Action handler resolving inline Git merge conflict blocks atomically through `UndoTree`.

use super::super::WorkbenchState;
use crate::workbench_app::controller::git_commit::conflict::{
    ConflictChoice, MergeConflictTarget, pack_resolve_target, reduce_resolve_merge_conflict,
};
use crate::workbench_app::emit::diff::inline_conflict::unpack_inline_conflict_action;
use crate::workbench_app::emit::project::commit::actions::{CommitE2Msg, reduce_commit_e2};

/// Dispatches an inline conflict action button (`0=Current, 1=Incoming, 2=Both, 3=Compare`).
pub(super) fn reduce_inline_conflict_action(
    state: &mut WorkbenchState,
    packed: u64,
) -> Result<(), String> {
    let (block_index, action_code) = unpack_inline_conflict_action(packed);
    if action_code == 3 {
        return reduce_commit_e2(state, CommitE2Msg::MergeOpen3Pane);
    }
    let Some(choice) = ConflictChoice::from_code(action_code) else {
        return Ok(());
    };
    reduce_resolve_merge_conflict(
        state,
        pack_resolve_target(MergeConflictTarget::BlockId(block_index), choice),
    )
}

#[cfg(test)]
mod tests {
    use crate::workbench_app::emit::diff::inline_conflict::{
        classify_visible_conflict_lines, pack_inline_conflict_action,
    };
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::messages::git_log_lsp::W9Msg;
    use crate::workbench_app::model::EditorLineView;

    const CONFLICT_DOC: &str =
        "top\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> topic\nbottom\n";

    fn make_conflict_lines(doc: &str) -> Vec<EditorLineView> {
        doc.lines()
            .enumerate()
            .map(|(i, text)| EditorLineView {
                number: i as u64 + 1,
                text: text.to_owned(),
                spans: Vec::new(),
                slice_applied: false,
                slice_start_byte: 0,
                slice_start_col: 0,
                cursor_in_slice: None,
            })
            .collect()
    }

    #[test]
    fn inline_conflict_ui_action_resolves_and_undoes_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "kode-inline-conflict-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("conflict.rs"), CONFLICT_DOC)
            .unwrap_or_else(|e| panic!("write failed: {e}"));
        let lines = make_conflict_lines(CONFLICT_DOC);
        let roles = classify_visible_conflict_lines(&lines);
        assert_eq!(roles.len(), lines.len());
        assert_eq!(roles[1].and_then(|r| r.header_block_index), Some(0));

        let mut session = crate::fixture::create_workbench_runtime_with_settings(
            &kode_core::WorkbenchSettings::new(),
            crate::workbench_app::shell_state::SettingsState::default(),
            kpui::prelude::HeadlessHost::new(kpui::prelude::Size::new(
                kpui::prelude::Px(1280.0),
                kpui::prelude::Px(820.0),
            )),
            &dir,
            kpui::prelude::WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("runtime failed: {e}"));
        let id = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .paths
            .borrow_mut()
            .intern("conflict.rs");
        session
            .dispatch_message(WorkbenchMsg::OpenFile(id))
            .unwrap_or_else(|e| panic!("open failed: {e}"));
        session
            .dispatch_message(WorkbenchMsg::W9(W9Msg::InlineConflictAction(
                pack_inline_conflict_action(0, 2),
            )))
            .unwrap_or_else(|e| panic!("accept both failed: {e}"));
        let resolved = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .controller
            .borrow()
            .active_document_snapshot()
            .map(|(t, _)| t)
            .unwrap_or_default();
        assert_eq!(resolved, "top\nours\ntheirs\nbottom\n");
        let undone_ok = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .controller
            .borrow_mut()
            .undo_active()
            .unwrap_or_else(|e| panic!("undo failed: {e}"));
        assert!(undone_ok, "expected single undo to revert inline conflict edit");
        let undone = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .controller
            .borrow()
            .active_document_snapshot()
            .map(|(t, _)| t)
            .unwrap_or_default();
        assert_eq!(undone, CONFLICT_DOC);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
