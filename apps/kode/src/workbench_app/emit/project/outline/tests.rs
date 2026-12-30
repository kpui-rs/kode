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

#[test]
fn outline_stable_path_ids_persist_collapse_across_line_edits_and_prefer_lsp_for_ctrl_f12() {
    use kode_lsp::LspDocumentSymbol;
    let before = vec![LspDocumentSymbol {
        name: "Server".to_owned(),
        kind: "struct".to_owned(),
        line: 10,
        col: 1,
        children: vec![LspDocumentSymbol {
            name: "start".to_owned(),
            kind: "fn".to_owned(),
            line: 15,
            col: 5,
            children: Vec::new(),
        }],
    }];
    let after_edit = vec![LspDocumentSymbol {
        name: "Server".to_owned(),
        kind: "struct".to_owned(),
        line: 42,
        col: 1,
        children: vec![LspDocumentSymbol {
            name: "start".to_owned(),
            kind: "fn".to_owned(),
            line: 47,
            col: 5,
            children: Vec::new(),
        }],
    }];
    let local = vec![crate::workbench_app::model::OutlineRow {
        name: "fallback_fn".to_owned(),
        kind: "fn",
        line: 1,
    }];

    // Ctrl+F12 prefers LSP documentSymbol over local AST fallback.
    let (src_kind, nodes_before) = select_ctrl_f12_symbols(&before, &local);
    assert_eq!(src_kind, OutlineSourceKind::Lsp);
    let (_, nodes_after) = select_ctrl_f12_symbols(&after_edit, &local);
    assert_eq!(nodes_before[0].id, nodes_after[0].id);
    assert_eq!(nodes_before[0].children[0].id, nodes_after[0].children[0].id);

    // Collapsed state survives line-number shifts.
    let mut state = OutlineState {
        follow_cursor: false,
        ..OutlineState::default()
    };
    state.apply_lsp_symbols(1, nodes_before);
    let server_id = state.nodes[0].id.clone();
    state.toggle_collapsed(&server_id);
    state.apply_lsp_symbols(2, nodes_after);
    assert!(state.collapsed_ids.contains(&server_id));
    let rows = state.flatten_visible(None);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].collapsed);

    // Falls back to local AST when LSP symbols are empty.
    let (fallback_kind, fallback_nodes) = select_ctrl_f12_symbols(&[], &local);
    assert_eq!(fallback_kind, OutlineSourceKind::Ast);
    assert_eq!(fallback_nodes[0].name, "fallback_fn");

    // Live breadcrumb symbol chain resolves nested Type > Fn.
    let chain = crate::workbench_app::emit::statusbar::actions::dd11::resolve_symbol_chain(
        &after_edit,
        &local,
        49,
    );
    assert_eq!(chain.len(), 2);
    assert_eq!(chain[0].label, "Server");
    assert_eq!(chain[1].label, "start");
}

#[test]
fn outline_sort_alpha_and_enclosing_sync_prefer_later_sibling_over_earlier_child() {
    let nodes = vec![
        OutlineNode {
            id: "Zebra".to_owned(),
            name: "Zebra".to_owned(),
            kind: "struct".to_owned(),
            line: 2,
            col: 1,
            children: vec![
                OutlineNode {
                    id: "Zebra::zeta".to_owned(),
                    name: "zeta".to_owned(),
                    kind: "fn".to_owned(),
                    line: 4,
                    col: 5,
                    children: Vec::new(),
                },
                OutlineNode {
                    id: "Zebra::alpha".to_owned(),
                    name: "alpha".to_owned(),
                    kind: "fn".to_owned(),
                    line: 8,
                    col: 5,
                    children: Vec::new(),
                },
            ],
        },
        OutlineNode {
            id: "Alpha".to_owned(),
            name: "Alpha".to_owned(),
            kind: "enum".to_owned(),
            line: 15,
            col: 1,
            children: Vec::new(),
        },
    ];
    let mut state = OutlineState::default();
    state.apply_lsp_symbols(1, nodes);

    // Caret at line 18 must match `Alpha` (line 15), NOT earlier nested `Zebra::alpha` (line 8).
    let rows = state.flatten_visible(Some(18));
    let active: Vec<&str> = rows
        .iter()
        .filter(|r| r.active_cursor)
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(active, vec!["Alpha"]);

    // Alphabetical sort orders siblings at every level case-insensitively.
    state.sort_alpha = true;
    let sorted = state.flatten_visible(Some(18));
    let names: Vec<&str> = sorted.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["Alpha", "Zebra", "alpha", "zeta"]);
}
