// @author kongweiguang
#![cfg_attr(
    not(test),
    allow(dead_code, reason = "B/E related-file resolver API exercised by unit tests; UI command not yet connected.")
)]
#![deny(unsafe_code)]

//! Bidirectional related-file resolver for `Alt+O` (`.h/.hpp <-> .c/.cpp`, `.rs <-> tests`).

use std::path::{Component, Path, PathBuf};

const C_HEADER_EXTS: &[&str] = &["h", "hpp", "hh", "hxx"];
const C_SOURCE_EXTS: &[&str] = &["c", "cpp", "cc", "cxx"];

/// Returns ordered candidate paths related to `path` without touching the filesystem.
#[must_use]
pub(crate) fn related_candidates(path: &Path) -> Vec<PathBuf> {
    let Some(ext_raw) = path.extension().and_then(|e| e.to_str()) else {
        return Vec::new();
    };
    let ext = ext_raw.to_ascii_lowercase();
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let mut out = Vec::new();
    if C_HEADER_EXTS.contains(&ext.as_str()) {
        push_c_companions(parent, stem, C_SOURCE_EXTS, &mut out);
    } else if C_SOURCE_EXTS.contains(&ext.as_str()) {
        push_c_companions(parent, stem, C_HEADER_EXTS, &mut out);
    } else if ext == "rs" {
        push_rust_companions(path, parent, stem, &mut out);
    }
    dedup_paths(&mut out, path);
    out
}

/// Resolves the first existing related file using the caller-supplied existence predicate.
#[must_use]
pub(crate) fn find_related_file(path: &Path, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    related_candidates(path).into_iter().find(|cand| exists(cand))
}

fn push_c_companions(parent: &Path, stem: &str, target_exts: &[&str], out: &mut Vec<PathBuf>) {
    for &target_ext in target_exts {
        out.push(parent.join(format!("{stem}.{target_ext}")));
    }
    let mirror_roots = mirror_dir_candidates(parent, &["include", "src"]);
    for dir in mirror_roots {
        for &target_ext in target_exts {
            out.push(dir.join(format!("{stem}.{target_ext}")));
        }
    }
}

fn push_rust_companions(path: &Path, parent: &Path, stem: &str, out: &mut Vec<PathBuf>) {
    let is_test_suffix = stem.ends_with("_test") || stem.ends_with("_tests");
    let in_tests_dir = path
        .components()
        .any(|c| matches!(c, Component::Normal(name) if name == "tests"));
    if is_test_suffix {
        let base = stem
            .strip_suffix("_tests")
            .or_else(|| stem.strip_suffix("_test"))
            .unwrap_or(stem);
        out.push(parent.join(format!("{base}.rs")));
        if let Some(grandparent) = parent.parent()
            && parent.file_name().is_some_and(|n| n == "tests")
        {
            out.push(grandparent.join(format!("{base}.rs")));
            out.push(grandparent.join("src").join(format!("{base}.rs")));
        }
        return;
    }
    if in_tests_dir {
        for dir in mirror_dir_candidates(parent, &["tests", "src"]) {
            out.push(dir.join(format!("{stem}.rs")));
        }
        if let Some(grandparent) = parent.parent()
            && parent.file_name().is_some_and(|n| n == "tests")
        {
            out.push(grandparent.join(format!("{stem}.rs")));
        }
        return;
    }
    out.push(parent.join(format!("{stem}_test.rs")));
    out.push(parent.join(format!("{stem}_tests.rs")));
    out.push(parent.join(stem).join("tests.rs"));
    out.push(parent.join("tests").join(format!("{stem}.rs")));
    for dir in mirror_dir_candidates(parent, &["src", "tests"]) {
        out.push(dir.join(format!("{stem}.rs")));
        out.push(dir.join(format!("{stem}_test.rs")));
    }
}

/// Replaces the first matching directory segment (`a <-> b`) to mirror `include/` <-> `src/` or `src/` <-> `tests/`.
fn mirror_dir_candidates(parent: &Path, pair: &[&str; 2]) -> Vec<PathBuf> {
    let components: Vec<Component<'_>> = parent.components().collect();
    let mut out = Vec::new();
    for (idx, comp) in components.iter().enumerate() {
        let Component::Normal(name) = comp else {
            continue;
        };
        let replacement = if *name == pair[0] {
            pair[1]
        } else if *name == pair[1] {
            pair[0]
        } else {
            continue;
        };
        let mut rebuilt = PathBuf::new();
        for (j, piece) in components.iter().enumerate() {
            if j == idx {
                rebuilt.push(replacement);
            } else {
                rebuilt.push(piece.as_os_str());
            }
        }
        out.push(rebuilt);
    }
    out
}

fn dedup_paths(candidates: &mut Vec<PathBuf>, origin: &Path) {
    let mut unique = Vec::with_capacity(candidates.len());
    for path in candidates.drain(..) {
        if path != origin && !unique.contains(&path) {
            unique.push(path);
        }
    }
    *candidates = unique;
}
