// @author kongweiguang

//! Real `DocumentRegistry` view projection with unique human-readable tab labels.

use std::collections::BTreeSet;

use kode_core::services::DocumentRegistry;

use crate::workbench_app::model::TabView;
use crate::workbench_app::syntax::is_markdown_path;

/// Builds one tab per live view, never one tab per retained but closed document.
pub(super) fn build_tabs(registry: &DocumentRegistry) -> Vec<TabView> {
    let active = registry.active_view();
    let mut tabs = Vec::new();
    for document in registry.documents() {
        for view_id in registry.views_for_document(document.document_id()) {
            if registry.view(view_id).is_none() {
                continue;
            }
            let path = document.display_path().to_string();
            tabs.push(TabView {
                view_id,
                label: file_label(&path).to_string(),
                active: active == Some(view_id),
                dirty: document.buffer().is_dirty(),
                markdown: is_markdown_path(&path),
                path,
            });
        }
    }
    disambiguate_labels(&mut tabs);
    tabs
}

/// Returns the initial file-name label without using it as an identity key.
pub(crate) fn file_label(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Uses shortest unique parent suffixes, then numeric suffixes for repeated views of one path.
pub(crate) fn disambiguate_labels(tabs: &mut [TabView]) {
    let paths: Vec<String> = tabs.iter().map(|tab| tab.path.clone()).collect();
    let labels: Vec<String> = tabs.iter().map(|tab| tab.label.clone()).collect();
    let mut updated = labels.clone();
    for index in 0..tabs.len() {
        let group: Vec<usize> = labels
            .iter()
            .enumerate()
            .filter(|(_, label)| **label == labels[index])
            .map(|(other, _)| other)
            .collect();
        if group.len() < 2 || group.iter().all(|other| paths[*other] == paths[index]) {
            continue;
        }
        let group_paths: Vec<&str> = group.iter().map(|other| paths[*other].as_str()).collect();
        updated[index] = unique_suffix(&paths[index], &group_paths);
    }
    for (tab, label) in tabs.iter_mut().zip(updated) {
        tab.label = label;
    }
    numeric_suffixes(tabs);
}

/// Finds the shortest suffix that distinguishes this path from same-name siblings.
fn unique_suffix(path: &str, group_paths: &[&str]) -> String {
    let component_count = path.split(['/', '\\']).count();
    for count in 1..=component_count {
        let candidate = suffix(path, count);
        let collision = group_paths
            .iter()
            .any(|other| *other != path && suffix(other, count) == candidate);
        if !collision {
            return candidate;
        }
    }
    path.to_string()
}

/// Returns at most `count` trailing path components.
fn suffix(path: &str, count: usize) -> String {
    let components: Vec<&str> = path.split(['/', '\\']).collect();
    components[components.len().saturating_sub(count)..].join("/")
}

/// Ensures even repeated views of the same document have distinct display labels.
fn numeric_suffixes(tabs: &mut [TabView]) {
    let mut used = BTreeSet::new();
    for tab in tabs {
        let base = tab.label.clone();
        if used.insert(base.clone()) {
            continue;
        }
        for suffix in 2_u64.. {
            let candidate = format!("{base} · {suffix}");
            if used.insert(candidate.clone()) {
                tab.label = candidate;
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortest_unique_suffix_and_numeric_labels_remain_distinct() {
        let paths = ["src/main.rs", "apps/src/main.rs", "src/main.rs"];
        let first = unique_suffix(paths[0], &paths);
        let second = unique_suffix(paths[1], &paths);
        assert_ne!(first, second);
        assert!(first.ends_with("main.rs"));
        assert!(second.ends_with("main.rs"));
    }

    #[test]
    fn numeric_suffixes_cannot_collide_with_natural_file_names() {
        let mut tabs = vec![
            test_tab(1, "main.rs"),
            test_tab(2, "main.rs"),
            test_tab(3, "main.rs · 2"),
        ];
        numeric_suffixes(&mut tabs);
        let labels: BTreeSet<&str> = tabs.iter().map(|tab| tab.label.as_str()).collect();
        assert_eq!(labels.len(), tabs.len());
        assert_eq!(tabs[0].label, "main.rs");
    }

    fn test_tab(id: u64, label: &str) -> TabView {
        TabView {
            view_id: kode_core::services::ViewId::new(id),
            label: label.to_string(),
            path: label.to_string(),
            active: false,
            dirty: false,
            markdown: false,
        }
    }
}
