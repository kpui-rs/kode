// @author kongweiguang
#![deny(unsafe_code)]

//! Ancestor-deduplicating `selection_roots()` and collision-safe copy destination naming.

use std::path::Path;

/// Removes duplicate paths and any descendant covered by an already-selected ancestor directory.
#[must_use]
pub(crate) fn selection_roots(paths: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = paths
        .iter()
        .map(|raw| raw.trim().replace('\\', "/").trim_matches('/').to_owned())
        .filter(|path| !path.is_empty())
        .collect();
    normalized.sort_by(|left, right| {
        let ld = left.bytes().filter(|&b| b == b'/').count();
        let rd = right.bytes().filter(|&b| b == b'/').count();
        ld.cmp(&rd).then_with(|| left.cmp(right))
    });
    normalized.dedup();
    let mut roots: Vec<String> = Vec::with_capacity(normalized.len());
    for candidate in normalized {
        let covered = roots.iter().any(|ancestor| is_same_or_descendant(ancestor, &candidate));
        if !covered {
            roots.push(candidate);
        }
    }
    roots
}

/// Detects whether `candidate` equals `ancestor` or sits beneath it (case-folded on Windows).
#[must_use]
pub(crate) fn is_same_or_descendant(ancestor: &str, candidate: &str) -> bool {
    if ancestor.is_empty() {
        return true;
    }
    if candidate.is_empty() {
        return false;
    }
    #[cfg(windows)]
    let (anc, cand) = (ancestor.to_ascii_lowercase(), candidate.to_ascii_lowercase());
    #[cfg(not(windows))]
    let (anc, cand) = (ancestor.to_owned(), candidate.to_owned());
    cand == anc
        || cand
            .strip_prefix(anc.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Returns a non-colliding copy target path (`foo copy.rs`, `foo copy 2.rs`, `.gitignore copy`).
#[must_use]
pub(crate) fn next_copy_destination(root: &Path, clean_dest: &str, file_name: &str) -> String {
    let join = |leaf: &str| {
        if clean_dest.is_empty() {
            leaf.to_owned()
        } else {
            format!("{clean_dest}/{leaf}")
        }
    };
    let direct = join(file_name);
    if std::fs::symlink_metadata(root.join(&direct)).is_err() {
        return direct;
    }
    let (stem, ext) = split_copy_stem_ext(file_name);
    let first = join(&format!("{stem} copy{ext}"));
    if std::fs::symlink_metadata(root.join(&first)).is_err() {
        return first;
    }
    let mut counter: u32 = 2;
    loop {
        let candidate = join(&format!("{stem} copy {counter}{ext}"));
        if std::fs::symlink_metadata(root.join(&candidate)).is_err() {
            return candidate;
        }
        counter = counter.saturating_add(1);
    }
}

/// Splits a filename into `(stem, extension)` while keeping dotfiles like `.gitignore` intact.
fn split_copy_stem_ext(file_name: &str) -> (&str, &str) {
    match file_name.rfind('.') {
        Some(dot) if dot > 0 => (&file_name[..dot], &file_name[dot..]),
        _ => (file_name, ""),
    }
}
