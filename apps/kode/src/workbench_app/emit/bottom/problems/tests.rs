// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for the grouped Problems tree, `FilterChipBar` actions, scope toggle,
//! `F2`/`Shift+F2` isolation, and diagnostic hover tooltip cards.

use super::{
    ACTION_CLEAR_FILTERS, ACTION_COLLAPSE_ALL, ACTION_EXPAND_ALL, ACTION_SCOPE_CURRENT,
    ACTION_SCOPE_PROJECT, ACTION_TOGGLE_ERRORS, ACTION_TOGGLE_FILE_BASE, ACTION_TOGGLE_INFO,
    ACTION_TOGGLE_WARNINGS, DiagnosticSeverityKind, ProblemsPanelState, ProblemsScope,
    collapse_diagnostic_message, severity_icon, split_display_path,
};
use crate::icons::KodeIcon;
use crate::workbench_app::lsp::ProblemItemView;
use crate::workbench_app::lsp::sync::hover_query::{
    DiagnosticHoverInfo, format_source_code_badge,
};

fn item(
    path: &str,
    line: u64,
    severity: DiagnosticSeverityKind,
    source: Option<&str>,
    code: Option<&str>,
    message: &str,
) -> ProblemItemView {
    ProblemItemView {
        path: path.to_owned(),
        line,
        column: 1,
        is_error: severity == DiagnosticSeverityKind::Error,
        severity,
        message: message.to_owned(),
        source: source.map(str::to_owned),
        code: code.map(str::to_owned),
    }
}

#[test]
fn collapses_multiline_diagnostic_message_onto_single_line() {
    let flat = collapse_diagnostic_message("mismatched types\n  expected `i32`, found `&str`");
    assert_eq!(flat, "mismatched types expected `i32`, found `&str`");
    assert!(!flat.contains('\n'));
}

#[test]
fn deduplicates_identical_and_contained_secondary_diagnostic_text() {
    assert_eq!(
        collapse_diagnostic_message(
            "expected one of `!`, `(`, found `;`\nexpected one of `!`, `(`, found `;`"
        ),
        "expected one of `!`, `(`, found `;`"
    );
    assert_eq!(
        collapse_diagnostic_message(
            "Syntax Error: expected one of `!`, `(`, found `;`\nexpected one of `!`, `(`"
        ),
        "Syntax Error: expected one of `!`, `(`, found `;`"
    );
    assert_eq!(
        collapse_diagnostic_message("expected one of `!`, `(`; expected one of `!`, `(`"),
        "expected one of `!`, `(`"
    );
    assert_eq!(
        collapse_diagnostic_message("expected one of `!`, `(` expected one of `!`, `(`"),
        "expected one of `!`, `(`"
    );
}

#[test]
fn splits_subdirectory_path_into_basename_and_dimmed_dir() {
    let (base, dir) = split_display_path("C:/repo/src/sub/demo.rs", "C:/repo");
    assert_eq!(base, "demo.rs");
    assert_eq!(dir, "src/sub");
    let (base_v, dir_v) = split_display_path(r"\\?\C:\repo\src\sub\demo.rs", r"\\?\C:\repo");
    assert_eq!(base_v, "demo.rs");
    assert_eq!(dir_v, "src/sub");
    let (base_m, dir_m) = split_display_path(r"C:\repo\src\demo.rs", r"\\?\C:\repo");
    assert_eq!(base_m, "demo.rs");
    assert_eq!(dir_m, "src");
    let (base_s, dir_s) = split_display_path("//?/C:/repo/src/broken.rs", r"\\?\C:\repo");
    assert_eq!(base_s, "broken.rs");
    assert_eq!(dir_s, "src");
}

#[test]
fn maps_problem_severity_to_distinct_vector_icons_and_filters_info() {
    assert_eq!(severity_icon(DiagnosticSeverityKind::Error), KodeIcon::ErrorCircle);
    assert_eq!(severity_icon(DiagnosticSeverityKind::Warning), KodeIcon::WarningTriangle);
    assert_eq!(severity_icon(DiagnosticSeverityKind::Info), KodeIcon::Info);
    assert_eq!(severity_icon(DiagnosticSeverityKind::Hint), KodeIcon::Info);

    let items = vec![
        item("lib.rs", 1, DiagnosticSeverityKind::Error, Some("rustc"), Some("E0308"), "err"),
        item("lib.rs", 2, DiagnosticSeverityKind::Warning, Some("rustc"), None, "warn"),
        item("lib.rs", 3, DiagnosticSeverityKind::Info, None, Some("I001"), "info"),
        item("lib.rs", 4, DiagnosticSeverityKind::Hint, None, None, "hint"),
    ];
    let mut state = ProblemsPanelState::new();
    assert!(!state.has_active_severity_filter());
    let counts = state.counts(&items);
    assert_eq!((counts.errors, counts.warnings, counts.info), (1, 1, 2));

    state.show_warnings = false;
    assert!(state.has_active_severity_filter());
    let without_warn = state.group_items(&items);
    let kept: Vec<_> = without_warn["lib.rs"].iter().map(|i| i.message.as_str()).collect();
    assert_eq!(kept, vec!["err", "info", "hint"]);

    state.show_info = false;
    let errors_only = state.group_items(&items);
    assert_eq!(errors_only["lib.rs"].len(), 1);
    assert_eq!(errors_only["lib.rs"][0].message, "err");

    state.clear_severity_filters();
    assert!(!state.has_active_severity_filter());
    assert_eq!(state.group_items(&items)["lib.rs"].len(), 4);
}

#[test]
fn collapse_and_expand_all_manage_file_group_state() {
    let items = vec![
        item("src/a.rs", 1, DiagnosticSeverityKind::Error, Some("rustc"), Some("E0001"), "a"),
        item("src/b.rs", 2, DiagnosticSeverityKind::Warning, None, None, "b"),
    ];
    let mut state = ProblemsPanelState::new();
    assert!(!state.is_collapsed("src/a.rs"));
    state.toggle_file("src/a.rs");
    assert!(state.is_collapsed("src/a.rs"));
    assert!(!state.is_collapsed("src/b.rs"));

    state.collapse_all(&items);
    assert!(state.is_collapsed("src/a.rs"));
    assert!(state.is_collapsed("src/b.rs"));

    state.expand_all();
    assert!(!state.is_collapsed("src/a.rs"));
    assert!(!state.is_collapsed("src/b.rs"));
}

#[test]
fn formats_source_code_badges_cleanly() {
    assert_eq!(format_source_code_badge(Some("rustc"), Some("E0308")).as_deref(), Some("rustc E0308"));
    assert_eq!(format_source_code_badge(Some("clippy"), None).as_deref(), Some("clippy"));
    assert_eq!(format_source_code_badge(None, Some("W001")).as_deref(), Some("W001"));
    assert_eq!(format_source_code_badge(Some("  "), Some("")), None);
}

#[test]
fn problems_summary_formats_singular_and_plural_counts() {
    use crate::workbench_app::i18n::{tr_args_in, tr_in};
    use kode_core::i18n::{ArgValue, LocaleId};

    let scope = tr_in(LocaleId::EnUs, "terminal-bottom-current-file");
    let fmt = |errors: i64, warnings: i64| {
        tr_args_in(
            LocaleId::EnUs,
            "common-problems-summary",
            &[
                ("scope", ArgValue::Str(&scope)),
                ("errors", ArgValue::Int(errors)),
                ("warnings", ArgValue::Int(warnings)),
            ],
        )
    };
    assert_eq!(fmt(0, 1), "Current File · 0 errors · 1 warning");
    assert_eq!(fmt(1, 0), "Current File · 1 error · 0 warnings");
    assert_eq!(fmt(1, 1), "Current File · 1 error · 1 warning");
    assert_eq!(fmt(2, 2), "Current File · 2 errors · 2 warnings");

    let zh_scope = tr_in(LocaleId::ZhCn, "terminal-bottom-current-file");
    let zh = tr_args_in(
        LocaleId::ZhCn,
        "common-problems-summary",
        &[
            ("scope", ArgValue::Str(&zh_scope)),
            ("errors", ArgValue::Int(0)),
            ("warnings", ArgValue::Int(1)),
        ],
    );
    assert_eq!(zh, format!("{zh_scope} · 0 个错误 · 1 个警告"));
}

#[test]
fn problems_action_dispatch_toggles_chips_scope_and_file_collapse() {
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::messages::git_log_lsp::W9Msg;
    let dir = std::env::temp_dir().join(format!("kode-w38-problems-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");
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
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    let send = |s: &mut crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>, payload: u64| {
        s.dispatch_message(WorkbenchMsg::W9(W9Msg::ProblemsAction(payload)))
            .unwrap_or_else(|e| panic!("action dispatch failed: {e}"));
    };
    send(&mut session, ACTION_TOGGLE_WARNINGS);
    send(&mut session, ACTION_TOGGLE_INFO);
    send(&mut session, ACTION_SCOPE_PROJECT);
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert!(st.0.shell.problems_project);
        assert_eq!(st.0.shell.w6.problems_panel.scope, ProblemsScope::Workspace);
        assert!(!st.0.shell.w6.problems_panel.show_warnings);
        assert!(!st.0.shell.w6.problems_panel.show_info);
    }
    send(&mut session, ACTION_CLEAR_FILTERS);
    send(&mut session, ACTION_SCOPE_CURRENT);
    send(&mut session, ACTION_TOGGLE_ERRORS);
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        assert!(!st.0.shell.problems_project);
        assert!(!st.0.shell.w6.problems_panel.show_errors);
        assert!(st.0.shell.w6.problems_panel.show_warnings);
        assert!(st.0.shell.w6.problems_panel.show_info);
    }
    let path_id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("{e}"))
        .0
        .paths
        .borrow_mut()
        .intern("src/main.rs");
    send(&mut session, ACTION_TOGGLE_FILE_BASE | path_id);
    assert!(
        session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .w6
            .problems_panel
            .is_collapsed("src/main.rs")
    );
    send(&mut session, ACTION_EXPAND_ALL);
    assert!(
        !session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .w6
            .problems_panel
            .is_collapsed("src/main.rs")
    );
    send(&mut session, ACTION_COLLAPSE_ALL);
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hover_diag_card_places_diagnostic_banner_at_top_with_source_code() {
    use crate::workbench_app::input::editor::hover::build_diagnostic_hover_card;
    use kode_lsp::HoverBlock;

    let hits = vec![DiagnosticHoverInfo {
        line: 3,
        start_col: 4,
        end_col: 12,
        severity: DiagnosticSeverityKind::Error,
        source: Some("rustc".to_owned()),
        code: Some("E0308".to_owned()),
        message: "mismatched types\nmismatched types".to_owned(),
    }];
    let card = build_diagnostic_hover_card(&hits);
    assert_eq!(card.blocks.len(), 1);
    match &card.blocks[0] {
        HoverBlock::DiagnosticBanner {
            is_error,
            code,
            message,
        } => {
            assert!(is_error);
            assert_eq!(code.as_deref(), Some("rustc E0308"));
            assert_eq!(message, "mismatched types");
        }
        other => panic!("expected DiagnosticBanner, got {other:?}"),
    }
}

#[test]
fn f2_command_palette_entries_exist_in_navigate_category() {
    use crate::workbench_app::quick_open::commands_catalog::{QuickOpenAction, resolved_commands};
    let defs = resolved_commands();
    let next = defs.iter().find(|d| d.id == "lsp.next_diagnostic");
    let prev = defs.iter().find(|d| d.id == "lsp.prev_diagnostic");
    assert_eq!(next.map(|d| d.action), Some(QuickOpenAction::NextDiagnostic));
    assert_eq!(prev.map(|d| d.action), Some(QuickOpenAction::PrevDiagnostic));
    assert_eq!(next.map(|d| d.category_key), Some("cmd-cat-nav"));
    assert_eq!(prev.map(|d| d.category_key), Some("cmd-cat-nav"));
}
