// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for dual-source LSP+AST Outline, initialism filtering, dynamic ellipsis, and flash pulse.

use super::*;

fn sample_tree(include_extra: bool) -> Vec<OutlineNode> {
    let mut children = vec![OutlineNode {
        id: "WorkbenchApp::new".to_owned(),
        name: "new".to_owned(),
        kind: "fn".to_owned(),
        line: 12,
        col: 5,
        children: Vec::new(),
    }];
    if include_extra {
        children.push(OutlineNode {
            id: "WorkbenchApp::render".to_owned(),
            name: "render".to_owned(),
            kind: "fn".to_owned(),
            line: 40,
            col: 5,
            children: Vec::new(),
        });
    }
    vec![OutlineNode {
        id: "WorkbenchApp".to_owned(),
        name: "WorkbenchApp".to_owned(),
        kind: "struct".to_owned(),
        line: 10,
        col: 1,
        children,
    }]
}

#[test]
fn outline_prefers_lsp_falls_back_to_local_symbols() {
    let mut state = OutlineState::default();
    state.apply_local_symbols(1, sample_tree(false));
    assert_eq!(state.source, OutlineSourceKind::Ast);
    state.toggle_collapsed("WorkbenchApp");
    assert!(state.collapsed_ids.contains("WorkbenchApp"));

    // LSP upgrade for newer revision preserves user's collapsed node set.
    state.apply_lsp_symbols(2, sample_tree(true));
    assert_eq!(state.source, OutlineSourceKind::Lsp);
    assert!(state.collapsed_ids.contains("WorkbenchApp"));

    // Stale AST snapshot cannot downgrade an active newer LSP tree.
    state.apply_local_symbols(2, sample_tree(false));
    assert_eq!(state.source, OutlineSourceKind::Lsp);

    // Follow-cursor auto-expands ancestor enclosing line 42 and highlights deepest node.
    let rows = state.flatten_visible(Some(42));
    assert_eq!(rows.len(), 3);
    assert!(!state.collapsed_ids.contains("WorkbenchApp"));
    assert!(rows.iter().any(|r| r.id == "WorkbenchApp::render" && r.active_cursor));
}

#[test]
fn outline_initialism_fuzzy_filter_and_dynamic_ellipsis() {
    assert!(matches_initialism_fuzzy("WorkbenchApp", "wba"));
    assert!(matches_initialism_fuzzy("WorkbenchApp", "work"));
    assert!(!matches_initialism_fuzzy("WorkbenchApp", "zzz"));

    let mut state = OutlineState::default();
    state.apply_lsp_symbols(1, sample_tree(true));
    state.filter_query = "wba".to_owned();
    let rows = state.flatten_visible(None);
    assert!(!rows.is_empty());
    assert_eq!(rows[0].name, "WorkbenchApp");

    // Wide dock preserves far more than the removed 28-char cap.
    let (_, wide_name, line_label) = format_outline_row_dynamic(
        "struct",
        "VeryLongWorkbenchSymbolNameExceedingOldCap",
        1024,
        0,
        420.0,
    );
    assert_eq!(line_label, ":1024");
    assert!(wide_name.chars().count() > 28);

    // Project-bottom height clamps to >= 72.0px, and flash fades over 450ms.
    state.set_project_bottom_height(20.0);
    assert_eq!(state.project_bottom_height_px, OUTLINE_PROJECT_BOTTOM_MIN_H_PX);
    state.trigger_flash(12, 1000);
    let flash = state.flash.unwrap_or_else(|| panic!("flash missing"));
    assert!((flash.intensity(1000) - 1.0).abs() < 0.01);
    assert!((flash.intensity(1225) - 0.5).abs() < 0.01);
    assert_eq!(flash.intensity(1450), 0.0);
}

#[test]
fn outline_symbol_kind_icons_map_distinct_categories() {
    assert_eq!(symbol_kind_icon("fn"), KodeIcon::Code);
    assert_eq!(symbol_kind_icon("method"), KodeIcon::Code);
    assert_eq!(symbol_kind_icon("struct"), KodeIcon::Tag);
    assert_eq!(symbol_kind_icon("enum"), KodeIcon::Outline);
    assert_eq!(symbol_kind_icon("const"), KodeIcon::Outline);
    assert_eq!(symbol_kind_icon("impl"), KodeIcon::Sliders);
    assert_eq!(symbol_kind_icon("mod"), KodeIcon::Folder);
    assert_eq!(symbol_kind_icon("unknown"), KodeIcon::File);
}
