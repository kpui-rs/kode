// @author kongweiguang
#![deny(unsafe_code)]

//! Focused modal conformance checks for state transitions and service integration.

use kode_core::services::{CommandId, InputDisposition, InputEvent, InputInterceptor};

use super::{
    MAX_VIM_COUNT, VIM_MODIFIER_CONTROL, VIM_MODIFIER_SHIFT, VimAction, VimInputInterceptor,
    VimInsertPosition, VimMode, VimMotion, VimOperator, VimSearchDirection,
};

/// Builds and offers one normalized input event to the production interceptor.
fn send(provider: &VimInputInterceptor, key: &str, modifiers: u8) -> InputDisposition {
    let event = InputEvent {
        key: key.to_owned(),
        modifiers,
    };
    provider.intercept(&event)
}

/// Confirms `i` enters Insert mode and Escape restores Normal mode.
#[test]
fn normal_insert_escape_transitions_modes() {
    let provider = VimInputInterceptor::new();
    assert_eq!(
        send(&provider, "i", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.insert"))
    );
    assert_eq!(provider.status().mode(), VimMode::Insert);
    assert_eq!(send(&provider, "Escape", 0), InputDisposition::Consumed);
    assert_eq!(provider.status().mode(), VimMode::Normal);
    assert_eq!(provider.take_action(), None);
}

/// Confirms `v` enters Visual mode and Escape leaves it.
#[test]
fn normal_visual_escape_transitions_modes() {
    let provider = VimInputInterceptor::new();
    assert_eq!(
        send(&provider, "v", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.visual"))
    );
    assert_eq!(provider.status().mode(), VimMode::Visual);
    assert_eq!(
        send(&provider, "v", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.visual"))
    );
    assert_eq!(provider.status().mode(), VimMode::Normal);
    assert_eq!(provider.take_action(), Some(VimAction::ExitVisual));
    assert_eq!(send(&provider, "Escape", 0), InputDisposition::Consumed);
    assert_eq!(provider.status().mode(), VimMode::Normal);
}

/// Confirms colon input is buffered in Command mode and Escape discards it.
#[test]
fn normal_command_escape_transitions_modes() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, ":", 0), InputDisposition::Consumed);
    assert_eq!(provider.status().mode(), VimMode::Command);
    assert_eq!(send(&provider, "w", 0), InputDisposition::Consumed);
    assert_eq!(provider.status().pending().command_line(), "w");
    assert_eq!(send(&provider, "Escape", 0), InputDisposition::Consumed);
    assert_eq!(provider.status().mode(), VimMode::Normal);
    assert_eq!(provider.status().pending().command_line(), "");
}

/// Confirms `3dw` combines the operator and motion count into one typed action.
#[test]
fn three_dw_dispatches_counted_delete() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "3", 0), InputDisposition::Pending);
    assert_eq!(send(&provider, "d", 0), InputDisposition::Pending);
    assert_eq!(
        send(&provider, "w", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.delete"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Operator {
            operator: VimOperator::Delete,
            motion: Some(VimMotion::WordForward),
            count: 3,
            linewise: false,
        })
    );
}

/// Confirms `2dd` emits a two-line delete action.
#[test]
fn two_dd_dispatches_linewise_delete() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "2", 0), InputDisposition::Pending);
    assert_eq!(send(&provider, "d", 0), InputDisposition::Pending);
    assert_eq!(
        send(&provider, "d", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.delete"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Operator {
            operator: VimOperator::Delete,
            motion: None,
            count: 2,
            linewise: true,
        })
    );
}

/// Confirms `gg` completes the pending document-start motion.
#[test]
fn gg_moves_to_document_start() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "g", 0), InputDisposition::Pending);
    assert_eq!(
        send(&provider, "g", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.motion"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Motion {
            motion: VimMotion::DocumentStart,
            count: None,
        })
    );
}

/// Confirms `10G` carries the requested document line to the host.
#[test]
fn ten_g_moves_to_requested_line() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "1", 0), InputDisposition::Pending);
    assert_eq!(send(&provider, "0", 0), InputDisposition::Pending);
    assert_eq!(
        send(&provider, "G", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.motion"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Motion {
            motion: VimMotion::DocumentEnd,
            count: Some(10),
        })
    );
}

/// Confirms `yy` emits a linewise yank action.
#[test]
fn yy_dispatches_linewise_yank() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "y", 0), InputDisposition::Pending);
    assert_eq!(
        send(&provider, "y", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.yank"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Operator {
            operator: VimOperator::Yank,
            motion: None,
            count: 1,
            linewise: true,
        })
    );
}

/// Confirms `c$` requests a change through line end and enters Insert mode.
#[test]
fn c_dollar_dispatches_change_to_line_end() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "c", 0), InputDisposition::Pending);
    assert_eq!(
        send(&provider, "$", VIM_MODIFIER_SHIFT),
        InputDisposition::Dispatch(CommandId::new("editor.vim.change"))
    );
    assert_eq!(provider.status().mode(), VimMode::Insert);
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Operator {
            operator: VimOperator::Change,
            motion: Some(VimMotion::LineEnd),
            count: 1,
            linewise: false,
        })
    );
}

/// Confirms arbitrarily long decimal input saturates at the documented count bound.
#[test]
fn count_overflow_clamps_at_maximum() {
    let provider = VimInputInterceptor::new();
    for digit in "999999999".chars() {
        assert_eq!(
            send(&provider, &digit.to_string(), 0),
            InputDisposition::Pending
        );
    }
    assert_eq!(provider.status().pending().count(), Some(MAX_VIM_COUNT));
    assert_eq!(
        send(&provider, "j", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.motion"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Motion {
            motion: VimMotion::Down,
            count: Some(MAX_VIM_COUNT),
        })
    );
}

/// Confirms Escape clears both pre-operator counts and a pending operator.
#[test]
fn escape_clears_pending_count_and_operator() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "7", 0), InputDisposition::Pending);
    assert_eq!(send(&provider, "Escape", 0), InputDisposition::Consumed);
    assert_eq!(provider.status().pending().count(), None);
    assert_eq!(send(&provider, "4", 0), InputDisposition::Pending);
    assert_eq!(send(&provider, "2", 0), InputDisposition::Pending);
    assert_eq!(send(&provider, "d", 0), InputDisposition::Pending);
    assert_eq!(provider.status().pending().operator_count(), Some(42));
    assert_eq!(send(&provider, "Escape", 0), InputDisposition::Consumed);
    assert!(!provider.status().pending().has_pending_input());
    assert_eq!(provider.status().pending().operator_count(), None);
}

/// Confirms Insert mode is consistently exited by Escape.
#[test]
fn escape_returns_insert_mode_to_normal() {
    let provider = VimInputInterceptor::new();
    let _ = send(&provider, "i", 0);
    assert_eq!(provider.status().mode(), VimMode::Insert);
    assert_eq!(send(&provider, "Escape", 0), InputDisposition::Consumed);
    assert_eq!(provider.status().mode(), VimMode::Normal);
}

/// Confirms a declarative modal mapping takes precedence over the built-in `h` motion.
#[test]
fn custom_modal_mapping_overrides_builtin_input() {
    let provider = VimInputInterceptor::new();
    assert_eq!(
        provider.register_mapping(
            VimMode::Normal,
            "h",
            VimAction::Command(CommandId::new("editor.custom.left")),
        ),
        Ok(None)
    );
    assert_eq!(
        send(&provider, "h", 0),
        InputDisposition::Dispatch(CommandId::new("editor.custom.left"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Command(CommandId::new("editor.custom.left")))
    );
    assert_eq!(
        provider.register_mapping(
            VimMode::Normal,
            "g g",
            VimAction::Command(CommandId::new("editor.custom.start")),
        ),
        Ok(None)
    );
    assert_eq!(send(&provider, "g", 0), InputDisposition::Pending);
    assert_eq!(
        send(&provider, "g", 0),
        InputDisposition::Dispatch(CommandId::new("editor.custom.start"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Command(CommandId::new("editor.custom.start")))
    );
}

/// Confirms an invalid operator continuation clears its buffer and leaves later input usable.
#[test]
fn invalid_sequence_resets_pending_buffer_without_sticking() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "d", 0), InputDisposition::Pending);
    assert_eq!(send(&provider, "z", 0), InputDisposition::Continue);
    assert!(!provider.status().pending().has_pending_input());
    assert_eq!(
        send(&provider, "i", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.insert"))
    );
    assert_eq!(provider.status().mode(), VimMode::Insert);
}

/// Confirms IME composition key names pass through while existing modal state remains intact.
#[test]
fn ime_composition_keys_are_never_consumed() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "d", 0), InputDisposition::Pending);
    assert_eq!(send(&provider, "Process", 0), InputDisposition::Continue);
    assert_eq!(
        provider.status().pending().operator(),
        Some(VimOperator::Delete)
    );
    assert_eq!(send(&provider, "Escape", 0), InputDisposition::Consumed);
    let _ = send(&provider, "i", 0);
    assert_eq!(
        send(&provider, "ImeStartComposition", 0),
        InputDisposition::Continue
    );
}

/// Confirms the provider implements the shared service trait and uses its typed command result.
#[test]
fn input_interceptor_trait_integration_uses_core_service_types() {
    fn assert_service<T: InputInterceptor>() {}

    assert_service::<VimInputInterceptor>();
    let provider = VimInputInterceptor::new();
    let service: &dyn InputInterceptor = &provider;
    let event = InputEvent {
        key: "u".to_owned(),
        modifiers: 0,
    };
    assert_eq!(
        service.intercept(&event),
        InputDisposition::Dispatch(CommandId::new("editor.vim.undo"))
    );
    assert_eq!(provider.take_action(), Some(VimAction::Undo));
}

/// Confirms all six standard insertion keys publish their cursor placement.
#[test]
fn all_insert_entry_keys_dispatch_expected_placement() {
    for (key, placement) in [
        ("i", VimInsertPosition::BeforeCursor),
        ("a", VimInsertPosition::AfterCursor),
        ("I", VimInsertPosition::LineStart),
        ("A", VimInsertPosition::LineEnd),
        ("o", VimInsertPosition::OpenBelow),
        ("O", VimInsertPosition::OpenAbove),
    ] {
        let provider = VimInputInterceptor::new();
        assert_eq!(
            send(&provider, key, 0),
            InputDisposition::Dispatch(CommandId::new("editor.vim.insert"))
        );
        assert_eq!(
            provider.take_action(),
            Some(VimAction::EnterInsert(placement))
        );
        assert_eq!(provider.status().mode(), VimMode::Insert);
    }
}

/// Confirms modified unhandled keys in Command mode remain available to the host.
#[test]
fn command_mode_passes_unhandled_modified_key_through() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, ":", 0), InputDisposition::Consumed);
    assert_eq!(
        send(&provider, "s", VIM_MODIFIER_CONTROL),
        InputDisposition::Continue
    );
    assert_eq!(provider.status().pending().command_line(), "");
}

/// Confirms linewise `cc` enters Insert mode after publishing a change action.
#[test]
fn cc_dispatches_linewise_change_and_enters_insert() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "c", 0), InputDisposition::Pending);
    assert_eq!(
        send(&provider, "c", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.change"))
    );
    assert_eq!(provider.status().mode(), VimMode::Insert);
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Operator {
            operator: VimOperator::Change,
            motion: None,
            count: 1,
            linewise: true,
        })
    );
}

/// Confirms Insert mode passes ordinary text to the editor's text and IME path.
#[test]
fn insert_mode_passes_text_input_through() {
    let provider = VimInputInterceptor::new();
    let _ = send(&provider, "i", 0);
    assert_eq!(send(&provider, "x", 0), InputDisposition::Continue);
    assert_eq!(provider.status().mode(), VimMode::Insert);
}

/// Confirms Ctrl+R is the supported redo chord using the core modifier convention.
#[test]
fn ctrl_r_dispatches_redo() {
    let provider = VimInputInterceptor::new();
    assert_eq!(
        send(&provider, "r", VIM_MODIFIER_CONTROL),
        InputDisposition::Dispatch(CommandId::new("editor.vim.redo"))
    );
    assert_eq!(provider.take_action(), Some(VimAction::Redo));
}

/// Confirms search triggers share the bounded command line and preserve direction.
#[test]
fn search_command_line_dispatches_query_and_direction() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, "/", 0), InputDisposition::Consumed);
    assert_eq!(send(&provider, "f", 0), InputDisposition::Consumed);
    assert_eq!(
        send(&provider, "Enter", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.search"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Search {
            direction: VimSearchDirection::Forward,
            query: "f".to_owned(),
        })
    );
}

/// Confirms `?` starts a backward search and `N` reverses the previous direction.
#[test]
fn backward_search_and_reverse_repeat_dispatch() {
    let provider = VimInputInterceptor::new();
    assert_eq!(
        send(&provider, "?", VIM_MODIFIER_SHIFT),
        InputDisposition::Consumed
    );
    assert_eq!(send(&provider, "x", 0), InputDisposition::Consumed);
    assert_eq!(
        send(&provider, "Enter", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.search"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::Search {
            direction: VimSearchDirection::Backward,
            query: "x".to_owned(),
        })
    );
    assert_eq!(
        send(&provider, "N", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.search"))
    );
    assert_eq!(
        provider.take_action(),
        Some(VimAction::RepeatSearch { reverse: true })
    );
}

/// Confirms an oversized command line remains bounded and its extra text is not re-routed.
#[test]
fn command_line_capacity_consumes_extra_text_without_growth() {
    let provider = VimInputInterceptor::new();
    assert_eq!(send(&provider, ":", 0), InputDisposition::Consumed);
    for _ in 0..4_096 {
        assert_eq!(send(&provider, "x", 0), InputDisposition::Consumed);
    }
    assert_eq!(provider.status().pending().command_line().len(), 4_096);
    assert_eq!(send(&provider, "x", 0), InputDisposition::Consumed);
    assert_eq!(provider.status().pending().command_line().len(), 4_096);
}
