// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for the `~300`-action registry and `WhenExpr` evaluator.

use std::collections::BTreeSet;

use super::*;

#[test]
fn action_registry_covers_seven_domains_with_unique_ids() {
    let reg = ActionRegistry::new();
    assert!(
        reg.len() >= 280 && reg.len() <= 340,
        "expected ~300 built-in actions, got {}",
        reg.len()
    );
    let mut ids = BTreeSet::new();
    for spec in reg.all() {
        assert!(ids.insert(spec.id), "duplicate action ID: {}", spec.id);
        assert!(!spec.title.is_empty());
        if let Some(expr) = spec.default_when {
            WhenExpr::parse(expr)
                .unwrap_or_else(|e| panic!("invalid default_when on {}: {e}", spec.id));
        }
    }
    for cat in [
        ActionCategory::File,
        ActionCategory::Editor,
        ActionCategory::Search,
        ActionCategory::Lsp,
        ActionCategory::Git,
        ActionCategory::View,
        ActionCategory::Tools,
    ] {
        assert!(reg.count_in_category(cat) >= 25, "sparse category: {cat:?}");
    }
}

#[test]
fn when_expr_precedence_negation_and_equality() {
    let expr = WhenExpr::parse(
        "editorTextFocus && (!inDiffView || editorLangId == 'rust') && mode != \"insert\"",
    )
    .unwrap_or_else(|e| panic!("parse failed: {e}"));

    let ctx_ok = WhenContext::new(&["editorTextFocus"], &[("editorLangId", "rs"), ("mode", "normal")]);
    assert!(expr.eval(&ctx_ok));

    let ctx_rust_diff = WhenContext::new(
        &["editorTextFocus", "inDiffView"],
        &[("editorLangId", "rust"), ("mode", "normal")],
    );
    assert!(expr.eval(&ctx_rust_diff));

    let ctx_insert = WhenContext::new(&["editorTextFocus"], &[("mode", "insert")]);
    assert!(!expr.eval(&ctx_insert));

    let ctx_bad_diff = WhenContext::new(
        &["editorTextFocus", "inDiffView"],
        &[("editorLangId", "python"), ("mode", "normal")],
    );
    assert!(!expr.eval(&ctx_bad_diff));

    assert!(WhenExpr::parse("editorTextFocus && (inDiffView").is_err());
    assert!(!when_may_overlap(
        WhenExpr::parse("inDiffView").ok().as_ref(),
        WhenExpr::parse("!inDiffView").ok().as_ref()
    ));
    assert!(!when_may_overlap(
        WhenExpr::parse("editorTextFocus").ok().as_ref(),
        WhenExpr::parse("gitLogFocus || commitPanelFocus").ok().as_ref()
    ));
}
