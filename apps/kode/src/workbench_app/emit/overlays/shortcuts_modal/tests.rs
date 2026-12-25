// @author kongweiguang
#![deny(unsafe_code)]

//! Unit tests for shortcut catalog completeness and live case-insensitive filtering.

use super::{SHORTCUT_CATALOG, SHORTCUT_CATEGORIES, ShortcutsModalState};

#[test]
fn catalog_covers_all_eight_categories_and_shortcuts_cheat_sheet_chord() {
    for &category in SHORTCUT_CATEGORIES {
        assert!(
            SHORTCUT_CATALOG
                .iter()
                .any(|entry| entry.category == category),
            "missing category {category}"
        );
    }
    assert!(
        SHORTCUT_CATALOG
            .iter()
            .any(|entry| { entry.chord == "Ctrl+K Ctrl+S" && entry.label == "common-sc-open-shortcuts" })
    );
}

#[test]
fn modal_state_filters_by_label_category_and_chord_case_insensitively() {
    let mut state = ShortcutsModalState::new();
    assert!(!state.is_open());
    state.open();
    assert!(state.is_open());
    assert_eq!(state.filtered_entries().len(), SHORTCUT_CATALOG.len());

    state.set_query("ctrl+shift+f");
    let by_chord = state.filtered_entries();
    assert!(!by_chord.is_empty());
    assert!(
        by_chord
            .iter()
            .all(|e| e.chord.eq_ignore_ascii_case("Ctrl+Shift+F"))
    );

    state.set_query("LSP");
    let by_cat = state.filtered_entries();
    assert!(by_cat.len() >= 3);
    assert!(by_cat.iter().all(|e| e.category == "common-shortcuts-cat-lsp"));

    let save_label = crate::workbench_app::i18n::tr("common-sc-save-file");
    state.set_query(save_label);
    let by_label = state.filtered_entries();
    assert!(by_label.iter().any(|e| e.chord == "Ctrl+S"));

    state.set_query("zz-no-such-shortcut");
    assert!(state.filtered_entries().is_empty());

    state.close();
    assert!(!state.is_open());
    assert!(state.query.is_empty());
}
