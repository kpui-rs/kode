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

#[test]
fn dotfile_filter_runs_before_compaction_and_enables_sole_child_collapse() {
    let raw = vec![
        row(1, "", "repo", 0, true),
        row(2, ".github", ".github", 1, true),
        row(3, ".github/workflows", "workflows", 2, true),
        row(4, ".github/workflows/ci.yml", "ci.yml", 3, false),
        row(5, "src", "src", 1, true),
        row(6, "src/.hidden", ".hidden", 2, true),
        row(7, "src/.hidden/secret.rs", "secret.rs", 3, false),
        row(8, "src/only", "only", 2, true),
        row(9, "src/only/app.rs", "app.rs", 3, false),
    ];
    let hidden = project_rows_with_options(
        &raw,
        "",
        true,
        &[],
        ExplorerViewOptions {
            sort_mode: crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode::Name,
            show_dotfiles: false,
            folders_first: true,
        },
    );
    let paths: Vec<&str> = hidden.iter().map(|r| r.path.as_str()).collect();
    // `.github/workflows/ci.yml` and `src/.hidden/secret.rs` vanish completely,
    // letting `src/only` compact cleanly into one row.
    assert_eq!(paths, vec!["", "src/only", "src/only/app.rs"]);
    assert_eq!(hidden[1].label, "src/only");
}

#[test]
fn sort_by_type_orders_full_subtrees_before_compaction_and_slicing() {
    let raw = vec![
        row(1, "", "repo", 0, true),
        row(2, "z.toml", "z.toml", 1, false),
        row(3, "m.rs", "m.rs", 1, false),
        row(4, "b.md", "b.md", 1, false),
        row(5, "src", "src", 1, true),
        row(6, "src/z.rs", "z.rs", 2, false),
        row(7, "src/a.md", "a.md", 2, false),
        row(8, "alpha", "alpha", 1, true),
        row(9, "alpha/x.toml", "x.toml", 2, false),
        row(10, "alpha/a.rs", "a.rs", 2, false),
        row(11, "a.rs", "a.rs", 1, false),
    ];
    let sorted = project_rows_with_options(
        &raw,
        "",
        true,
        &[],
        ExplorerViewOptions {
            sort_mode: crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode::Type,
            show_dotfiles: true,
            folders_first: true,
        },
    );
    let paths: Vec<&str> = sorted.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "",
            "alpha",
            "alpha/a.rs",
            "alpha/x.toml",
            "src",
            "src/a.md",
            "src/z.rs",
            "b.md",
            "a.rs",
            "m.rs",
            "z.toml",
        ]
    );
}

struct ProjectionScratch(std::path::PathBuf);

impl ProjectionScratch {
    fn new(tag: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!(
            "kode-explorer-proj-{tag}-{}-{nonce}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".github/workflows"))
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join(".github/workflows/ci.yml"), "name: ci\n")
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join(".github/workflows/release.yml"), "name: rel\n")
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join(".gitignore"), "target/\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("alpha")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("alpha/b.toml"), "a = 1\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("alpha/a.md"), "# hi\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("zeta")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("zeta/z.rs"), "fn z() {}\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("c.toml"), "c = 1\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("b.rs"), "fn b() {}\n").unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(root.join("a.md"), "# a\n").unwrap_or_else(|e| panic!("{e}"));
        for i in 0..10 {
            let ext = match i % 3 {
                0 => "toml",
                1 => "md",
                _ => "rs",
            };
            std::fs::write(root.join(format!("item{i:02}.{ext}")), "x\n")
                .unwrap_or_else(|e| panic!("{e}"));
        }
        Self(root)
    }
}

impl Drop for ProjectionScratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settle_controller(controller: &mut KodeWorkbench) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        controller.poll_explorer();
        if !controller.explorer_has_pending() {
            return;
        }
        std::thread::yield_now();
    }
    panic!("Explorer did not settle");
}

#[test]
fn scrolling_past_hidden_dotdir_never_leaks_children_and_has_no_bottom_gap() {
    use crate::workbench_app::shell_state::DrawerMode;
    let scratch = ProjectionScratch::new("dotdir-scroll");
    let mut wb = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle_controller(&mut wb);
    for dir in [".github", ".github/workflows", "alpha", "zeta"] {
        let _ = wb.expand_directory(dir);
        settle_controller(&mut wb);
    }
    // Sanity: with dotfiles visible, `.github` and its workflow children are present.
    let all_visible = wb.explorer_projected_rows("");
    assert!(all_visible.iter().any(|r| r.path.contains("ci.yml")));
    let visible_with_dots = all_visible.len();

    // Hide dotfiles on the authoritative controller and verify cache invalidation.
    let next_opts = wb.toggle_explorer_dotfiles();
    assert!(!next_opts.show_dotfiles);
    let filtered = wb.explorer_projected_rows("");
    assert!(filtered.len() < visible_with_dots);
    assert!(
        filtered
            .iter()
            .all(|r| !r.path.starts_with('.') && !r.path.contains("workflows")),
        "hidden dot-directory or descendants leaked into projection: {:?}",
        filtered.iter().map(|r| &r.path).collect::<Vec<_>>()
    );
    assert_eq!(wb.explorer_total_rows(""), filtered.len());

    // Scroll at every offset including past `.github` and past the bottom; verify
    // zero leaked children, exact total count, and full bottom viewport (zero blank gap).
    let viewport_h = 260.0;
    let expected_visible = crate::explorer::viewport::visible_rows(
        wb.pane_heights(),
        viewport_h,
        DrawerMode::Hidden,
        false,
        false,
    );
    assert!(filtered.len() > expected_visible);
    for offset in [0, 1, 2, 4, 8, 999] {
        let (slice, total, clamped, _) =
            wb.explorer_projection(viewport_h, DrawerMode::Hidden, false, offset, None, None);
        assert_eq!(total, filtered.len());
        assert!(
            slice
                .iter()
                .all(|r| !r.path.starts_with('.') && !r.path.contains("workflows"))
        );
        let expected_end = (clamped + expected_visible + 2).min(filtered.len());
        assert_eq!(slice.as_slice(), &filtered[clamped..expected_end]);
    }
    let (tail_slice, _, end_offset, _) =
        wb.explorer_projection(viewport_h, DrawerMode::Hidden, false, 999, None, None);
    assert_eq!(end_offset, filtered.len() - expected_visible);
    assert_eq!(tail_slice.len(), expected_visible);
}

#[test]
fn sort_by_type_matches_keyboard_navigation_across_scroll_boundaries() {
    use crate::explorer::ExplorerKey;
    use crate::workbench_app::shell_state::DrawerMode;
    let scratch = ProjectionScratch::new("sort-nav-parity");
    let mut wb = KodeWorkbench::new(&scratch.0).unwrap_or_else(|e| panic!("{e}"));
    settle_controller(&mut wb);
    for dir in ["alpha", "zeta"] {
        let _ = wb.expand_directory(dir);
        settle_controller(&mut wb);
    }
    // Hide dotfiles and enable Sort by Type on the controller.
    let _ = wb.toggle_explorer_dotfiles();
    let opts = wb.toggle_explorer_sort_mode();
    assert_eq!(
        opts.sort_mode,
        crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode::Type
    );

    let projected = wb.explorer_projected_rows("");
    let projected_paths: Vec<String> = projected.iter().map(|r| r.path.clone()).collect();
    // Verify top-level files are grouped by extension (md -> rs -> toml) after folders.
    let root_files: Vec<&str> = projected
        .iter()
        .filter(|r| r.depth == 1 && !r.has_children)
        .map(|r| r.label.as_str())
        .collect();
    let first_rs = root_files
        .iter()
        .position(|l| l.ends_with(".rs"))
        .unwrap_or_else(|| panic!("expected .rs files"));
    let first_toml = root_files
        .iter()
        .position(|l| l.ends_with(".toml"))
        .unwrap_or_else(|| panic!("expected .toml files"));
    let last_md = root_files
        .iter()
        .rposition(|l| l.ends_with(".md"))
        .unwrap_or_else(|| panic!("expected .md files"));
    assert!(last_md < first_rs && first_rs < first_toml, "bad type order: {root_files:?}");

    // Verify contiguous viewport slices concatenated equal the full projection.
    let viewport_h = 260.0;
    let (head, total, _, _) =
        wb.explorer_projection(viewport_h, DrawerMode::Hidden, false, 0, None, None);
    let (tail, total_tail, end_off, _) =
        wb.explorer_projection(viewport_h, DrawerMode::Hidden, false, 999, None, None);
    assert_eq!(total, projected.len());
    assert_eq!(total_tail, projected.len());
    assert_eq!(head.as_slice(), &projected[..head.len()]);
    assert_eq!(tail.as_slice(), &projected[end_off..end_off + tail.len()]);

    // Walk Down through every row with keyboard navigation and verify exact rendered order.
    wb.select_explorer_path(projected_paths[0].clone());
    let mut visited = vec![projected_paths[0].clone()];
    for _ in 1..projected_paths.len() {
        let _ = wb
            .navigate_explorer("", ExplorerKey::Down)
            .unwrap_or_else(|e| panic!("{e}"));
        let idx = wb
            .selected_explorer_row_index("")
            .unwrap_or_else(|| panic!("missing selection"));
        visited.push(projected_paths[idx].clone());
    }
    assert_eq!(visited, projected_paths);

    // Step back Up once and confirm exact reverse order.
    let _ = wb
        .navigate_explorer("", ExplorerKey::Up)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        wb.selected_explorer_row_index(""),
        Some(projected_paths.len() - 2)
    );
}

#[test]
fn temp_workspace_sort_by_name_type_and_folders_first_toggle() {
    use crate::workbench_app::emit::project::explorer::view_options::ExplorerSortMode;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!(
        "kode-w52-sort-ws-{}-{nonce}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("zeta_dir")).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(root.join("alpha.toml"), "a = 1\n").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(root.join("beta.rs"), "fn b() {}\n").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(root.join("gamma.md"), "# g\n").unwrap_or_else(|e| panic!("{e}"));

    let mut wb = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("{e}"));
    settle_controller(&mut wb);
    let child_paths = |wb: &KodeWorkbench| -> Vec<String> {
        wb.explorer_projected_rows("")
            .into_iter()
            .filter(|r| r.depth == 1)
            .map(|r| r.path)
            .collect()
    };

    assert_eq!(
        child_paths(&wb),
        vec!["zeta_dir", "alpha.toml", "beta.rs", "gamma.md"]
    );
    wb.set_explorer_sort_mode(ExplorerSortMode::Type);
    assert_eq!(
        child_paths(&wb),
        vec!["zeta_dir", "gamma.md", "beta.rs", "alpha.toml"]
    );
    wb.toggle_explorer_folders_first();
    wb.set_explorer_sort_mode(ExplorerSortMode::Name);
    assert_eq!(
        child_paths(&wb),
        vec!["alpha.toml", "beta.rs", "gamma.md", "zeta_dir"]
    );
    wb.set_explorer_sort_mode(ExplorerSortMode::Type);
    assert_eq!(
        child_paths(&wb),
        vec!["zeta_dir", "gamma.md", "beta.rs", "alpha.toml"]
    );

    drop(wb);
    let _ = std::fs::remove_dir_all(&root);
}
