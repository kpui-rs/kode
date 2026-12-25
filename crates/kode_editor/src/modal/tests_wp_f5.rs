// @author kongweiguang
#![deny(unsafe_code)]

//! Wave F / WP-F5 deterministic regression tests for Vim mode, Ex commands, Surround,
//! Visual-Block edits, `vim.handleKeys` arbitration, and macro recursion safety.

use kode_core::services::{CommandId, InputDisposition, InputEvent, InputInterceptor};

use super::{
    CursorShape, ExCommand, MAX_MACRO_DEPTH, TextObjectScope, VIM_MODIFIER_ALT,
    VIM_MODIFIER_CONTROL, VIM_MODIFIER_SHIFT, VimAction, VimDocPos, VimHandleKeys,
    VimInputInterceptor, VimMacroError, VimMode, VimMotion, VimOperator, VimTextObjectKind,
    VimTextObjectSpec, apply_ex_substitute, apply_surround_add, apply_surround_change,
    apply_surround_delete, apply_visual_block_delete, apply_visual_block_insert,
    find_text_object_range, parse_ex_command,
};

fn send(provider: &VimInputInterceptor, key: &str, modifiers: u8) -> InputDisposition {
    provider.intercept(&InputEvent {
        key: key.to_owned(),
        modifiers,
    })
}

#[test]
fn vim_ctrl_key_arbitration_preserves_ide_shortcuts() {
    let vim = VimInputInterceptor::new();
    let table = VimHandleKeys::default();
    // IDE shortcuts stay reachable in Normal mode.
    assert!(!table.should_vim_handle(
        VimMode::Normal,
        &InputEvent {
            key: "n".to_owned(),
            modifiers: VIM_MODIFIER_CONTROL | VIM_MODIFIER_SHIFT,
        }
    ));
    assert_eq!(
        send(&vim, "n", VIM_MODIFIER_CONTROL | VIM_MODIFIER_SHIFT),
        InputDisposition::Continue
    );
    assert_eq!(
        send(&vim, "a", VIM_MODIFIER_CONTROL | VIM_MODIFIER_SHIFT),
        InputDisposition::Continue
    );
    assert_eq!(
        send(&vim, "s", VIM_MODIFIER_CONTROL | VIM_MODIFIER_ALT),
        InputDisposition::Continue
    );
    assert_eq!(
        send(&vim, "s", VIM_MODIFIER_CONTROL),
        InputDisposition::Continue
    );
    assert_eq!(
        send(&vim, "e", VIM_MODIFIER_CONTROL),
        InputDisposition::Continue
    );
    assert_eq!(
        send(&vim, "Tab", VIM_MODIFIER_CONTROL),
        InputDisposition::Continue
    );
    // Vim scrolling / redo / visual-block chords remain active when enabled.
    assert_eq!(
        send(&vim, "d", VIM_MODIFIER_CONTROL),
        InputDisposition::Dispatch(CommandId::new("editor.vim.motion"))
    );
    assert_eq!(
        vim.take_action(),
        Some(VimAction::Motion {
            motion: VimMotion::HalfPageDown,
            count: None,
        })
    );
    assert_eq!(
        send(&vim, "u", VIM_MODIFIER_CONTROL),
        InputDisposition::Dispatch(CommandId::new("editor.vim.motion"))
    );
    assert_eq!(
        vim.take_action(),
        Some(VimAction::Motion {
            motion: VimMotion::HalfPageUp,
            count: None,
        })
    );
    assert_eq!(
        send(&vim, "v", VIM_MODIFIER_CONTROL),
        InputDisposition::Dispatch(CommandId::new("editor.vim.visual"))
    );
    assert_eq!(vim.status().mode(), VimMode::VisualBlock);
    assert_eq!(vim.status().pill_label(), "V-BLOCK");
    assert_eq!(vim.status().cursor_shape(), CursorShape::Block);
}

#[test]
fn vim_ex_substitute_and_visual_block_edit() {
    let parsed = parse_ex_command(":%s/foo/bar/gi").unwrap();
    let ExCommand::Substitute(spec) = parsed else {
        panic!("expected substitute command, got {parsed:?}");
    };
    let (replaced, count) = apply_ex_substitute("foo FOO\nbaz foo\n", &spec, 1).unwrap();
    assert_eq!(count, 3);
    assert_eq!(replaced, "bar bar\nbaz bar\n");

    assert_eq!(parse_ex_command(":w").unwrap(), ExCommand::Write);
    assert_eq!(parse_ex_command(":q!").unwrap(), ExCommand::Quit { force: true });
    assert_eq!(parse_ex_command(":wq").unwrap(), ExCommand::WriteQuit);
    assert_eq!(parse_ex_command(":qa!").unwrap(), ExCommand::QuitAll { force: true });
    assert_eq!(
        parse_ex_command(":e src/main.rs").unwrap(),
        ExCommand::EditPath("src/main.rs".to_owned())
    );
    assert_eq!(parse_ex_command(":42").unwrap(), ExCommand::GoToLine(42));

    let inserted = apply_visual_block_insert(
        "aaa\nbbb\nccc\n",
        VimDocPos { line: 0, col: 1 },
        VimDocPos { line: 2, col: 1 },
        "//",
    );
    assert_eq!(inserted, "a//aa\nb//bb\nc//cc\n");

    let deleted = apply_visual_block_delete(
        "01234\nabcde\nvwxyz\n",
        VimDocPos { line: 0, col: 1 },
        VimDocPos { line: 1, col: 2 },
    );
    assert_eq!(deleted, "034\nade\nvwxyz\n");
}

#[test]
fn vim_macro_recursion_depth_cap_16() {
    assert_eq!(MAX_MACRO_DEPTH, 16);
    let vim = VimInputInterceptor::new();
    // Record self-recursive macro: qa @a q
    assert_eq!(send(&vim, "q", 0), InputDisposition::Pending);
    assert_eq!(
        send(&vim, "a", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.macro"))
    );
    assert_eq!(vim.status().recording_macro(), Some('a'));
    assert_eq!(send(&vim, "@", VIM_MODIFIER_SHIFT), InputDisposition::Pending);
    assert_eq!(
        send(&vim, "a", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.macro"))
    );
    assert_eq!(
        send(&vim, "q", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.macro"))
    );
    assert_eq!(vim.status().recording_macro(), None);

    // Playback must abort cleanly at MAX_MACRO_DEPTH without overflowing the stack.
    assert_eq!(vim.play_macro('a', 1), Err(VimMacroError::DepthExceeded));
    assert_eq!(vim.play_macro('z', 1), Err(VimMacroError::EmptyRegister('z')));
}

#[test]
fn vim_text_objects_and_surround_nested_brackets() {
    let vim = VimInputInterceptor::new();
    // ci"
    assert_eq!(send(&vim, "c", 0), InputDisposition::Pending);
    assert_eq!(vim.status().cursor_shape(), CursorShape::Underline);
    assert_eq!(send(&vim, "i", 0), InputDisposition::Pending);
    assert_eq!(
        send(&vim, "\"", VIM_MODIFIER_SHIFT),
        InputDisposition::Dispatch(CommandId::new("editor.vim.change"))
    );
    assert_eq!(vim.status().mode(), VimMode::Insert);
    assert_eq!(vim.status().cursor_shape(), CursorShape::Bar);
    assert_eq!(
        vim.take_action(),
        Some(VimAction::TextObjectOperator {
            operator: VimOperator::Change,
            spec: VimTextObjectSpec {
                scope: TextObjectScope::Inner,
                kind: VimTextObjectKind::DoubleQuote,
            },
            count: 1,
        })
    );

    // Nested parentheses pairing
    let nested = "fn call(a, (b + c), d)";
    let inner = find_text_object_range(
        nested,
        13,
        VimTextObjectSpec {
            scope: TextObjectScope::Inner,
            kind: VimTextObjectKind::Paren,
        },
    )
    .unwrap();
    assert_eq!(&nested[inner.0..inner.1], "b + c");

    // HTML/XML tag text object
    let html = "<span>hello</span>";
    let tag_inner = find_text_object_range(
        html,
        8,
        VimTextObjectSpec {
            scope: TextObjectScope::Inner,
            kind: VimTextObjectKind::Tag,
        },
    )
    .unwrap();
    assert_eq!(&html[tag_inner.0..tag_inner.1], "hello");

    // Surround add / change / delete
    let added = apply_surround_add(
        "hello world",
        1,
        VimTextObjectSpec {
            scope: TextObjectScope::Inner,
            kind: VimTextObjectKind::Word,
        },
        '"',
    )
    .unwrap();
    assert_eq!(added, "\"hello\" world");
    assert_eq!(apply_surround_change(&added, 2, '"', '[').unwrap(), "[hello] world");
    assert_eq!(apply_surround_delete("[hello] world", 2, '[').unwrap(), "hello world");
}

#[test]
fn vim_marks_registers_and_g_operators() {
    let vim = VimInputInterceptor::new();
    // Named register "a
    assert_eq!(send(&vim, "\"", VIM_MODIFIER_SHIFT), InputDisposition::Pending);
    assert_eq!(
        send(&vim, "a", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.register"))
    );
    assert_eq!(vim.take_action(), Some(VimAction::SelectRegister { name: 'a' }));

    // Mark ma and 'a
    assert_eq!(send(&vim, "m", 0), InputDisposition::Pending);
    assert_eq!(
        send(&vim, "a", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.mark"))
    );
    assert_eq!(vim.take_action(), Some(VimAction::SetMark { name: 'a' }));
    assert_eq!(send(&vim, "'", 0), InputDisposition::Pending);
    assert_eq!(
        send(&vim, "a", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.motion"))
    );
    assert_eq!(
        vim.take_action(),
        Some(VimAction::JumpMark {
            name: 'a',
            linewise: true,
        })
    );

    // gU operator + w motion
    assert_eq!(send(&vim, "g", 0), InputDisposition::Pending);
    assert_eq!(send(&vim, "U", VIM_MODIFIER_SHIFT), InputDisposition::Pending);
    assert_eq!(
        send(&vim, "w", 0),
        InputDisposition::Dispatch(CommandId::new("editor.vim.operator"))
    );
    assert_eq!(
        vim.take_action(),
        Some(VimAction::Operator {
            operator: VimOperator::Uppercase,
            motion: Some(VimMotion::WordForward),
            count: 1,
            linewise: false,
        })
    );
}

#[test]
fn vim_insert_ctrl_bracket_exits_to_normal_and_clears_command_prefix() {
    let vim = VimInputInterceptor::new();
    let _ = send(&vim, "i", 0);
    assert_eq!(vim.status().mode(), VimMode::Insert);
    assert_eq!(send(&vim, "[", VIM_MODIFIER_CONTROL), InputDisposition::Consumed);
    assert_eq!(vim.status().mode(), VimMode::Normal);

    assert_eq!(send(&vim, ":", 0), InputDisposition::Consumed);
    assert_eq!(vim.status().command_prefix(), Some(':'));
    assert_eq!(send(&vim, "w", 0), InputDisposition::Consumed);
    assert_eq!(vim.status().pending().command_line(), "w");
    assert_eq!(send(&vim, "Escape", 0), InputDisposition::Consumed);
    assert_eq!(vim.status().command_prefix(), None);
}
