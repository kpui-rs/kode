// @author kongweiguang
#![deny(unsafe_code)]

use super::*;
use kode_core::workspace::GitFileStatus;
use kpui::types::RowKey;

/// Builds an explicit preorder row with a stable registered identity.
fn row(id: u64, path: &str, label: &str, depth: u16, directory: bool) -> ExplorerRow {
    ExplorerRow {
        key: RowKey::new(id).unwrap_or_else(|| panic!("nonzero")),
        path: path.to_owned(),
        label: label.to_owned(),
        depth,
        expanded: directory,
        has_children: directory,
        status: GitFileStatus::Clean,
        badge: None,
        selected: false,
        dirty_descendant: false,
    }
}

#[test]
fn filter_and_compaction_precede_deep_viewport_and_scrollbar() {
    let mut raw = vec![
        row(1, "", "repo", 0, true),
        row(2, "src", "src", 1, true),
        row(3, "src/main", "main", 2, true),
    ];
    for i in 0..40 {
        raw.push(row(
            10 + i,
            &format!("src/main/needle{i}.rs"),
            &format!("needle{i}.rs"),
            3,
            false,
        ));
    }
    raw.push(row(100, "ignore.txt", "ignore.txt", 1, false));
    let projected = project_rows(&raw, "needle", true);
    assert_eq!(projected.len(), 42);
    assert_eq!(projected[1].path, "src/main");
    assert_eq!(projected[1].key, raw[2].key);
    let viewport = crate::workbench_app::shell_state::ListViewport::new(999, 8, 2, projected.len());
    assert_eq!(viewport.first_visible, projected.len() - 8);
    let slice = &projected[viewport.visible_range()];
    assert_eq!(slice.len(), 8);
    assert!(slice.iter().all(|row| row.path.contains("needle")));
    let thumb = crate::workbench_app::emit::scrollbar::compute_thumb(
        viewport.first_visible,
        8,
        projected.len(),
        8.0 * crate::theme::metrics::TREE_ROW,
    )
    .unwrap_or_else(|| panic!("expected overflow thumb"));
    assert!((thumb.top_px + thumb.height_px - 8.0 * crate::theme::metrics::TREE_ROW).abs() < 0.01);
}

#[test]
fn matching_directory_keeps_all_ancestors_before_compaction() {
    let raw = vec![
        row(1, "", "repo", 0, true),
        row(2, "src", "src", 1, true),
        row(3, "src/main", "main", 2, true),
        row(4, "src/main/target", "target", 3, true),
    ];
    let result = project_rows(&raw, "target", false);
    assert_eq!(
        result
            .iter()
            .map(|row| row.path.as_str())
            .collect::<Vec<_>>(),
        vec!["", "src", "src/main", "src/main/target"]
    );
}
