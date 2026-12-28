// @author kongweiguang
#![deny(unsafe_code)]

//! Signature help, format-on-save, and popup lifecycle regression tests.

use crate::workbench_app::lsp_bridge::LspBridge;

#[allow(
    clippy::too_many_lines,
    reason = "One regression covers signature highlighting, format-on-save, and popup lifecycles"
)]
#[test]
fn wp_p7_3b_signature_param_highlight_format_on_save_and_popup_lifecycles() {
    use super::real_ops::{CodeActionEntry, WorkspaceSymbolEntry, format_on_save_enabled};
    use crate::workbench_app::lsp_bridge::intelligence::split_signature_active_param;

    let (p0, a0, s0) =
        split_signature_active_param("fn map<T, U>(items: Vec<T>, f: Fn(T) -> U)", 0);
    assert_eq!(p0, "fn map<T, U>(");
    assert_eq!(a0, "items: Vec<T>");
    assert_eq!(s0, ", f: Fn(T) -> U)");

    let (p1, a1, s1) = split_signature_active_param("fn add(left: i32, right: i32) -> i32", 1);
    assert_eq!(p1, "fn add(left: i32, ");
    assert_eq!(a1, "right: i32");
    assert_eq!(s1, ") -> i32");

    let (p2, a2, s2) = split_signature_active_param("fn add(left: i32) -> i32", 5);
    assert_eq!(p2, "fn add(left: i32) -> i32");
    assert_eq!(a2, "");
    assert_eq!(s2, "");

    assert!(format_on_save_enabled(
        "{\n  // comment\n  \"editor.formatOnSave\": true\n}"
    ));
    assert!(!format_on_save_enabled(
        "{ \"editor.formatOnSave\": false }"
    ));
    assert!(!format_on_save_enabled("{}"));
    assert!(!format_on_save_enabled("not jsonc"));

    let mut bridge = LspBridge::new();
    bridge.intel_mut().open_code_actions(vec![CodeActionEntry {
        title: "Import std::fmt".to_owned(),
        kind: Some("quickfix".to_owned()),
        plan: None,
    }]);
    assert!(bridge.intel().code_actions.open);
    assert_eq!(bridge.intel().code_actions.items.len(), 1);

    bridge.intel_mut().open_workspace_symbols(
        "add".to_owned(),
        vec![WorkspaceSymbolEntry {
            name: "add".to_owned(),
            kind_label: "fn",
            path: "src/lib.rs".to_owned(),
            line: 1,
            col: 1,
        }],
    );
    assert!(bridge.intel().workspace_symbols.open);
    bridge.close_popups();
    assert!(!bridge.intel().code_actions.open);
    assert!(!bridge.intel().workspace_symbols.open);

    use crate::workbench_app::emit::overlays::lsp_popups::extra::format_rename_preview_path;
    assert_eq!(
        format_rename_preview_path(
            r"\\?\c:\Users\dev\AppData\Local\Temp\p72e-ra-crate\src\lib.rs",
            r"C:\Users\dev\AppData\Local\Temp\p72e-ra-crate",
            38,
        ),
        "src/lib.rs"
    );
    let elided = format_rename_preview_path(
        "C:/very/deep/nested/directory/structure/outside/workspace/module/main.rs",
        "C:/other/root",
        28,
    );
    assert!(
        elided.starts_with("..."),
        "expected leading ellipsis: {elided}"
    );
    assert!(
        elided.ends_with("module/main.rs"),
        "expected filename tail: {elided}"
    );
    assert!(
        elided.chars().count() <= 28,
        "expected <= 28 chars: {elided}"
    );
    // Multi-byte UTF-8 boundary check: must not panic on non-ASCII paths.
    let utf8_out = format_rename_preview_path(
        "C:/测试/目录/文件名非常长的一段路径/lib.rs",
        "C:/测试/短",
        24,
    );
    assert!(utf8_out.chars().count() <= 24);

    // Peek popup must anchor near the editor caret, never at top-left (0, 0).
    let peek_origin =
        crate::workbench_app::emit::overlays::lsp_popups::extra::compute_caret_popup_origin(
            kpui::prelude::Point::new(kpui::prelude::Px(360.0), kpui::prelude::Px(220.0)),
            18.0,
            kpui::prelude::Size::new(kpui::prelude::Px(420.0), kpui::prelude::Px(260.0)),
            kpui::prelude::Size::new(kpui::prelude::Px(1280.0), kpui::prelude::Px(820.0)),
        );
    assert!(
        peek_origin.x.0 >= 300.0,
        "peek x anchored too far left: {}",
        peek_origin.x.0
    );
    assert!(
        peek_origin.y.0 >= 100.0,
        "peek y anchored too far top: {}",
        peek_origin.y.0
    );
}
