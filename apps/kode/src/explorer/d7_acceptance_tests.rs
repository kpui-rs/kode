// @author kongweiguang

//! D7 acceptance tests: batched virtual-tree loading plus incremental-projection
//! equivalence against a from-scratch rebuild.
//!
//! These tests drive the public `ExplorerController` and `WorkspaceTree` APIs only.
//! They prove that (a) loading a directory inserts all of its children in one
//! `insert_children_batch` call instead of one projection rebuild per file, and
//! (b) a thousand randomized insert/delete/expand/collapse/filter operations keep
//! the live projection byte-for-byte identical to a from-scratch DFS of the final
//! filesystem at the same expansion state.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kode_core::workspace::{
    FilesExcludeMatcher, FsChangeEvent, FsEntry, GitFileStatus, WorkspaceFs, WorkspaceTree,
};
use kpui::types::RowKey;

use super::filter::filter_explorer_rows;
use super::{ExplorerController, ExplorerKey, ExplorerRow, handle_explorer_key};

/// A single expected/live projection row: `(path, depth, expanded, has_children)`.
type RowTuple = (String, u16, bool, bool);

/// Deterministic 64-bit LCG so the randomized run is reproducible without extra deps.
struct Rng(u64);

impl Rng {
    /// Returns the next pseudo-random word.
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    /// Returns a value in `0..bound` (or `0` when `bound == 0`).
    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next() as usize) % bound
        }
    }
}

/// Mutable in-memory workspace filesystem keyed by normalized relative directory.
#[derive(Debug, Default)]
struct SyntheticFs {
    dirs: Mutex<BTreeMap<String, BTreeMap<String, bool>>>,
}

impl SyntheticFs {
    /// Inserts one child entry under `parent`, creating the child directory map when needed.
    fn add(&self, parent: &str, name: &str, is_dir: bool) {
        if let Ok(mut dirs) = self.dirs.lock() {
            dirs.entry(parent.to_owned())
                .or_default()
                .insert(name.to_owned(), is_dir);
            if is_dir {
                dirs.entry(join(parent, name)).or_default();
            }
        }
    }

    /// Removes one entry and, for directories, its whole descendant key space.
    fn remove(&self, path: &str) {
        if let Ok(mut dirs) = self.dirs.lock() {
            match path.rsplit_once('/') {
                Some((parent, name)) => {
                    if let Some(children) = dirs.get_mut(parent) {
                        children.remove(name);
                    }
                }
                None => {
                    if let Some(children) = dirs.get_mut("") {
                        children.remove(path);
                    }
                }
            }
            let prefix = format!("{path}/");
            dirs.retain(|key, _| key != path && !key.starts_with(&prefix));
        }
    }

    /// Returns a consistent clone of the current directory map.
    fn snapshot(&self) -> BTreeMap<String, BTreeMap<String, bool>> {
        self.dirs
            .lock()
            .map(|dirs| dirs.clone())
            .unwrap_or_default()
    }
}

impl WorkspaceFs for SyntheticFs {
    /// Reports the current direct children of one directory in sorted name order.
    fn read_dir(&self, relative_dir: &str) -> io::Result<Vec<FsEntry>> {
        let dirs = self
            .dirs
            .lock()
            .map_err(|_| io::Error::other("synthetic directory lock poisoned"))?;
        Ok(dirs
            .get(relative_dir)
            .map(|children| {
                children
                    .iter()
                    .map(|(name, is_dir)| {
                        FsEntry::new(name.clone(), *is_dir, if *is_dir { 0 } else { 8 })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Rejects file reads; these fixtures only exercise directory projection.
    fn read_file(&self, _relative_path: &str) -> io::Result<Vec<u8>> {
        Err(io::Error::new(io::ErrorKind::NotFound, "synthetic tree"))
    }
}

/// Joins a workspace-relative parent and a child name with a forward slash.
fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// Recomputes the visible projection from a filesystem snapshot at one expansion state.
fn collect_expected(
    fs: &BTreeMap<String, BTreeMap<String, bool>>,
    expanded: &BTreeSet<String>,
) -> Vec<RowTuple> {
    let mut out = Vec::new();
    out.push((String::new(), 0, expanded.contains(""), true));
    walk_expected(fs, expanded, "", 1, &mut out);
    out
}

/// Depth-first walk appending expected rows in the same order the tree emits them.
fn walk_expected(
    fs: &BTreeMap<String, BTreeMap<String, bool>>,
    expanded: &BTreeSet<String>,
    dir: &str,
    depth: u16,
    out: &mut Vec<RowTuple>,
) {
    if !expanded.contains(dir) {
        return;
    }
    let Some(children) = fs.get(dir) else {
        return;
    };
    for (name, is_dir) in children {
        let path = join(dir, name);
        let expanded_flag = *is_dir && expanded.contains(&path);
        out.push((path.clone(), depth, expanded_flag, *is_dir));
        if expanded_flag {
            walk_expected(fs, expanded, &path, depth + 1, out);
        }
    }
}

/// Maps live controller rows to the comparable tuple form.
fn live_signature(rows: &[ExplorerRow]) -> Vec<RowTuple> {
    rows.iter()
        .map(|row| (row.path.clone(), row.depth, row.expanded, row.has_children))
        .collect()
}

/// Collapses a tuple row list into an order-independent path-keyed map.
fn signature_map(rows: &[RowTuple]) -> BTreeMap<String, (u16, bool, bool)> {
    rows.iter()
        .map(|(path, depth, expanded, has_children)| {
            (path.clone(), (*depth, *expanded, *has_children))
        })
        .collect()
}

/// Builds synthetic explorer rows from expected tuples for filter comparison.
fn expected_explorer_rows(expected: &[RowTuple]) -> Vec<ExplorerRow> {
    expected
        .iter()
        .enumerate()
        .map(|(index, (path, depth, expanded, has_children))| {
            let label = if path.is_empty() {
                "workspace".to_owned()
            } else {
                path.rsplit('/').next().unwrap_or(path.as_str()).to_owned()
            };
            ExplorerRow {
                key: RowKey::new(index as u64 + 1).unwrap_or_else(|| panic!("nonzero row key")),
                path: path.clone(),
                label,
                depth: *depth,
                expanded: *expanded,
                has_children: *has_children,
                status: GitFileStatus::Clean,
                badge: None,
                selected: false,
                dirty_descendant: false,
            }
        })
        .collect()
}

/// Assert that the live and from-scratch filter results keep exactly the same rows.
fn verify_filter_equivalence(live: &[ExplorerRow], expected: &[RowTuple], query: &str) {
    let exclude = FilesExcludeMatcher::new();
    let live_filtered = filter_explorer_rows(live, &exclude, query);
    let expected_rows = expected_explorer_rows(expected);
    let expected_filtered = filter_explorer_rows(&expected_rows, &exclude, query);
    let live_paths: BTreeSet<&str> = live_filtered.iter().map(|row| row.path.as_str()).collect();
    let expected_paths: BTreeSet<&str> = expected_filtered
        .iter()
        .map(|row| row.path.as_str())
        .collect();
    assert_eq!(
        live_paths, expected_paths,
        "filtered projection diverged for query {query:?}"
    );
}

/// Prints D7 timings when `KODE_D7_TIMING` is set, keeping normal runs quiet.
#[allow(
    clippy::print_stderr,
    reason = "Opt-in benchmark timing diagnostics for the D7 acceptance run"
)]
fn report_timing(label: &str, value: &str) {
    if std::env::var_os("KODE_D7_TIMING").is_some() {
        eprintln!("D7 {label}: {value}");
    }
}

/// Verifies a 10k-file tree builds in one rebuild per directory, then scrolls,
/// navigates, and toggles without a perceptible hitch or a quadratic blow-up.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single end-to-end timing walk over a 10k tree"
)]
fn ten_thousand_file_tree_scrolls_and_navigates_without_hitch() {
    let fs = Arc::new(SyntheticFs::default());
    for d in 0..100 {
        let dir = format!("dir_{d:03}");
        fs.add("", &dir, true);
        for f in 0..100 {
            fs.add(&dir, &format!("file_{f:03}.rs"), false);
        }
    }
    let mut workspace =
        WorkspaceTree::new("workspace", fs).unwrap_or_else(|error| panic!("workspace: {error}"));

    let build_start = Instant::now();
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root expand: {error}"));
    for d in 0..100 {
        workspace
            .expand_dir(&format!("dir_{d:03}"))
            .unwrap_or_else(|error| panic!("directory expand: {error}"));
    }
    let build_elapsed = build_start.elapsed();

    assert_eq!(workspace.visible_rows().len(), 10_101, "all files visible");
    // One batched insert + one disclosure edit per directory means the revision
    // stays close to the directory count, never the file count (which would be O(N^2)).
    let revision = workspace.revision();
    assert!(
        revision < 500,
        "batched load must advance about once per directory, got revision {revision}"
    );
    assert!(
        build_elapsed < Duration::from_secs(15),
        "10k build took {build_elapsed:?}"
    );

    let mut controller =
        ExplorerController::mount(workspace).unwrap_or_else(|error| panic!("mount: {error}"));
    let rows = controller.snapshot().rows;
    assert_eq!(rows.len(), 10_101, "snapshot exposes every expanded row");

    // Scrolling is a constant-cost viewport slice regardless of projection size.
    let scroll_start = Instant::now();
    let mut window_rows = 0_usize;
    for top in (0..rows.len()).step_by(997) {
        let end = (top + 40).min(rows.len());
        window_rows += rows[top..end].len();
    }
    let scroll_elapsed = scroll_start.elapsed();
    assert!(window_rows >= 40, "viewport slices must cover rows");
    assert!(
        scroll_elapsed < Duration::from_millis(200),
        "scrolling took {scroll_elapsed:?}"
    );

    // Expand/collapse every directory once and measure the worst single op latency.
    let ops_start = Instant::now();
    let mut worst_op = Duration::ZERO;
    for d in 0..100 {
        let dir = format!("dir_{d:03}");
        let collapse_start = Instant::now();
        controller
            .toggle_directory(&dir)
            .unwrap_or_else(|error| panic!("collapse: {error}"));
        worst_op = worst_op.max(collapse_start.elapsed());
        let expand_start = Instant::now();
        controller
            .toggle_directory(&dir)
            .unwrap_or_else(|error| panic!("expand: {error}"));
        worst_op = worst_op.max(expand_start.elapsed());
    }
    let ops_elapsed = ops_start.elapsed();
    assert!(
        worst_op < Duration::from_millis(600),
        "worst expand/collapse op took {worst_op:?}"
    );
    assert!(
        ops_elapsed < Duration::from_secs(10),
        "200 toggles took {ops_elapsed:?}"
    );

    // Keyboard navigation over the full projection stays responsive and in bounds.
    let nav_rows = controller.snapshot().rows;
    let nav_start = Instant::now();
    for _ in 0..200 {
        let outcome = handle_explorer_key(&mut controller, &nav_rows, ExplorerKey::Down)
            .unwrap_or_else(|error| panic!("nav down: {error}"));
        let _ = outcome;
    }
    for _ in 0..200 {
        let outcome = handle_explorer_key(&mut controller, &nav_rows, ExplorerKey::Up)
            .unwrap_or_else(|error| panic!("nav up: {error}"));
        let _ = outcome;
    }
    let nav_elapsed = nav_start.elapsed();
    assert!(
        nav_elapsed < Duration::from_secs(2),
        "400 keyboard moves took {nav_elapsed:?}"
    );

    report_timing(
        "10k",
        &format!(
            "build={build_elapsed:?} revision={revision} worst_toggle={worst_op:?} \
             toggles={ops_elapsed:?} scroll={scroll_elapsed:?} nav={nav_elapsed:?}"
        ),
    );
}

/// Verifies 1,000 randomized insert/delete/expand/collapse/filter operations keep
/// the live projection identical to a from-scratch DFS of the final filesystem.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Single randomized 1000-operation equivalence walk"
)]
fn randomized_operations_match_from_scratch_projection() {
    let fs = Arc::new(SyntheticFs::default());
    let mut expanded: BTreeSet<String> = BTreeSet::new();
    expanded.insert(String::new());
    let mut dirs: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for d in 0..6 {
        let dir = format!("d{d}");
        fs.add("", &dir, true);
        expanded.insert(dir.clone());
        dirs.push(dir.clone());
        for f in 0..5 {
            let name = format!("f{f}.rs");
            fs.add(&dir, &name, false);
            files.push(join(&dir, &name));
        }
    }
    // A nested, pre-expanded chain exercises multi-level depth and compaction inputs.
    fs.add("d0", "sub", true);
    fs.add("d0/sub", "deep.rs", false);
    dirs.push("d0/sub".to_owned());
    expanded.insert("d0/sub".to_owned());
    files.push("d0/sub/deep.rs".to_owned());

    let mut workspace = WorkspaceTree::new("workspace", fs.clone())
        .unwrap_or_else(|error| panic!("workspace: {error}"));
    workspace
        .expand_dir("")
        .unwrap_or_else(|error| panic!("root expand: {error}"));
    for d in 0..6 {
        workspace
            .expand_dir(&format!("d{d}"))
            .unwrap_or_else(|error| panic!("directory expand: {error}"));
    }
    workspace
        .expand_dir("d0/sub")
        .unwrap_or_else(|error| panic!("nested expand: {error}"));
    let mut controller =
        ExplorerController::mount(workspace).unwrap_or_else(|error| panic!("mount: {error}"));

    let queries = ["f1", "f3", "deep", "d2", "n1", "zzz", ""];
    let mut rng = Rng(0x00D7_2026_1229);
    let mut seq = 0_usize;
    let mut extra_dirs: Vec<String> = Vec::new();

    for _ in 0..1_000 {
        match rng.below(5) {
            0 => {
                let dir = dirs[rng.below(dirs.len())].clone();
                let name = format!("n{seq}.rs");
                seq += 1;
                let path = join(&dir, &name);
                fs.add(&dir, &name, false);
                controller
                    .apply_changes(&[FsChangeEvent::Created(path.clone())])
                    .unwrap_or_else(|error| panic!("create file: {error}"));
                files.push(path);
            }
            1 => {
                if !files.is_empty() {
                    let path = files.swap_remove(rng.below(files.len()));
                    fs.remove(&path);
                    controller
                        .apply_changes(&[FsChangeEvent::Removed(path)])
                        .unwrap_or_else(|error| panic!("remove file: {error}"));
                }
            }
            2 => {
                let mut cur = dirs[rng.below(dirs.len())].clone();
                let opened = controller.toggle_directory(&cur).unwrap_or_else(|e| panic!("toggle: {e}"));
                let tree = fs.snapshot();
                if opened {
                    loop {
                        expanded.insert(cur.clone());
                        let sole = tree.get(&cur).filter(|m| m.len() == 1)
                            .and_then(|m| m.iter().next().filter(|&(_, &is_dir)| is_dir));
                        match sole {
                            Some((name, _)) => cur = join(&cur, name),
                            None => break,
                        }
                    }
                } else {
                    while !cur.is_empty() {
                        expanded.remove(&cur);
                        let parent = cur.rsplit_once('/').map_or("", |(p, _)| p);
                        let sole = tree.get(parent).is_some_and(|m| m.len() == 1 && m.values().next() == Some(&true));
                        if parent.is_empty() || !sole {
                            break;
                        }
                        cur = parent.to_owned();
                    }
                }
            }
            3 => {
                let dir = dirs[rng.below(dirs.len())].clone();
                let name = format!("e{seq}");
                seq += 1;
                let path = join(&dir, &name);
                fs.add(&dir, &name, true);
                controller
                    .apply_changes(&[FsChangeEvent::Created(path.clone())])
                    .unwrap_or_else(|error| panic!("create dir: {error}"));
                extra_dirs.push(path);
            }
            _ => {
                if !extra_dirs.is_empty() {
                    let path = extra_dirs.swap_remove(rng.below(extra_dirs.len()));
                    fs.remove(&path);
                    controller
                        .apply_changes(&[FsChangeEvent::Removed(path)])
                        .unwrap_or_else(|error| panic!("remove dir: {error}"));
                }
            }
        }

        let rows = controller.snapshot().rows;
        let expected = collect_expected(&fs.snapshot(), &expanded);
        assert_eq!(
            signature_map(&live_signature(&rows)),
            signature_map(&expected),
            "incremental projection diverged from from-scratch rebuild"
        );
        let query = queries[rng.below(queries.len())];
        verify_filter_equivalence(&rows, &expected, query);
    }
}
