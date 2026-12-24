// @author kongweiguang

//! Symlink-preserving path normalization and Windows prefix-equivalence containment helpers.

use std::path::{Component, Path, PathBuf};

use super::super::repo::canonicalize_or_keep;

/// Result of checking whether a candidate path sits under the canonical workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::git) enum WorkspaceContainment {
    Inside(PathBuf),
    Outside,
    Ambiguous,
}

/// Classifies `candidate` relative to `workspace_root` using lexical and physical identity checks.
///
/// On Windows, falls back to comparing the physical directory identity of the matching-depth
/// ancestor prefix so differently cased NTFS paths and UNC/verbatim aliases stay anchored to
/// `workspace_root` while case-sensitive sibling directories remain distinct. Ambiguous prefixes
/// (such as `..` segments or reparse points) never trigger descendant canonicalization.
pub(in crate::git) fn classify_workspace_containment(
    candidate: &Path,
    workspace_root: &Path,
) -> WorkspaceContainment {
    if let Some(relative) = strip_workspace_prefix(candidate, workspace_root) {
        if has_parent_dir(candidate) || has_parent_dir(&relative) {
            return WorkspaceContainment::Ambiguous;
        }
        return WorkspaceContainment::Inside(relative);
    }
    #[cfg(windows)]
    {
        classify_windows_containment_by_identity(candidate, workspace_root)
    }
    #[cfg(not(windows))]
    {
        WorkspaceContainment::Outside
    }
}

/// Matches a Windows candidate ancestor prefix against `workspace_root` by physical identity.
#[cfg(windows)]
fn classify_windows_containment_by_identity(
    candidate: &Path,
    workspace_root: &Path,
) -> WorkspaceContainment {
    use kode_buffer::buffer::file_ownership::{physical_identity_of_dir, same_physical_identity};

    let root_count = workspace_root
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .count();
    if root_count == 0 {
        return WorkspaceContainment::Outside;
    }
    let mut prefix = PathBuf::new();
    let mut cand_iter = candidate
        .components()
        .filter(|component| !matches!(component, Component::CurDir));
    for _ in 0..root_count {
        let Some(component) = cand_iter.next() else {
            return WorkspaceContainment::Outside;
        };
        if matches!(component, Component::ParentDir) {
            return WorkspaceContainment::Ambiguous;
        }
        prefix.push(component.as_os_str());
    }
    let Ok(root_id) = physical_identity_of_dir(workspace_root) else {
        return WorkspaceContainment::Ambiguous;
    };
    if root_id.volume_serial == 0 && root_id.file_index == 0 {
        return WorkspaceContainment::Ambiguous;
    }
    match physical_identity_of_dir(&prefix) {
        Ok(prefix_id) => {
            if same_physical_identity(&prefix_id, &root_id) {
                let mut relative = PathBuf::new();
                for rest in cand_iter {
                    if matches!(rest, Component::ParentDir) {
                        return WorkspaceContainment::Ambiguous;
                    }
                    relative.push(rest.as_os_str());
                }
                WorkspaceContainment::Inside(relative)
            } else if cand_iter.any(|component| matches!(component, Component::ParentDir)) {
                WorkspaceContainment::Ambiguous
            } else {
                WorkspaceContainment::Outside
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if cand_iter.any(|component| matches!(component, Component::ParentDir)) {
                WorkspaceContainment::Ambiguous
            } else {
                WorkspaceContainment::Outside
            }
        }
        Err(_) => match std::fs::symlink_metadata(&prefix) {
            Ok(meta) if meta.file_type().is_symlink() => WorkspaceContainment::Ambiguous,
            Ok(meta) if meta.file_type().is_file() => WorkspaceContainment::Outside,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                WorkspaceContainment::Outside
            }
            _ => WorkspaceContainment::Ambiguous,
        },
    }
}

/// Strips `workspace_root` from `candidate` while equating equivalent Windows path prefixes.
///
/// Matches `\\?\C:\...` with `C:\...` (and ASCII drive-letter case) as well as `\\?\UNC\`
/// with `\\` before walking components, so ordinary Windows paths never bypass symlink-preserving
/// containment checks under a canonicalized workspace root.
pub(in crate::git) fn strip_workspace_prefix(
    candidate: &Path,
    workspace_root: &Path,
) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut cand_iter = candidate
            .components()
            .filter(|component| !matches!(component, Component::CurDir));
        for root_component in workspace_root
            .components()
            .filter(|component| !matches!(component, Component::CurDir))
        {
            let cand_component = cand_iter.next()?;
            if !components_equivalent_windows(cand_component, root_component) {
                return None;
            }
        }
        let mut relative = PathBuf::new();
        for rest in cand_iter {
            relative.push(rest.as_os_str());
        }
        Some(relative)
    }
    #[cfg(not(windows))]
    {
        candidate
            .strip_prefix(workspace_root)
            .ok()
            .map(Path::to_path_buf)
    }
}

/// Compares two path components while normalizing Windows verbatim disk and UNC prefixes.
#[cfg(windows)]
fn components_equivalent_windows(left: Component<'_>, right: Component<'_>) -> bool {
    use std::path::Prefix;

    match (left, right) {
        (Component::Prefix(lp), Component::Prefix(rp)) => match (lp.kind(), rp.kind()) {
            (
                Prefix::Disk(ld) | Prefix::VerbatimDisk(ld),
                Prefix::Disk(rd) | Prefix::VerbatimDisk(rd),
            ) => ld.eq_ignore_ascii_case(&rd),
            (
                Prefix::UNC(ls, lsh) | Prefix::VerbatimUNC(ls, lsh),
                Prefix::UNC(rs, rsh) | Prefix::VerbatimUNC(rs, rsh),
            ) => ls == rs && lsh == rsh,
            _ => lp.as_os_str() == rp.as_os_str(),
        },
        (Component::RootDir, Component::RootDir) => true,
        (Component::Normal(ln), Component::Normal(rn)) => ln == rn,
        _ => false,
    }
}

/// Returns `true` when any path component is `..`.
pub(super) fn has_parent_dir(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

/// Walks downward from a canonical root, keeping symlink entries and their descendants verbatim.
///
/// Never pops above `canonical_root` if a `..` component is passed defensively; appends `..`
/// directly via `OsString` so Windows verbatim paths cannot silently collapse the root boundary.
pub(in crate::git) fn preserve_symlinks_under(canonical_root: &Path, relative: &Path) -> PathBuf {
    let mut current = canonical_root.to_path_buf();
    let mut depth = 0usize;
    let mut stopped_at_symlink = false;
    for component in relative.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if stopped_at_symlink || depth == 0 {
                    push_raw_component(&mut current, component.as_os_str());
                    stopped_at_symlink = true;
                } else {
                    current.pop();
                    depth -= 1;
                }
            }
            other => {
                current.push(other.as_os_str());
                depth += 1;
                if !stopped_at_symlink {
                    match std::fs::symlink_metadata(&current) {
                        Ok(meta) if meta.file_type().is_symlink() => stopped_at_symlink = true,
                        Ok(_) => {}
                        Err(_) => stopped_at_symlink = true,
                    }
                }
            }
        }
    }
    current
}

/// Appends one path segment without triggering `PathBuf::push("..")` verbatim normalization.
fn push_raw_component(path: &mut PathBuf, segment: &std::ffi::OsStr) {
    let ends_with_sep = path
        .as_os_str()
        .as_encoded_bytes()
        .last()
        .is_some_and(|byte| matches!(byte, b'/' | b'\\'));
    let raw = path.as_mut_os_string();
    if !raw.is_empty() && !ends_with_sep {
        raw.push(std::path::MAIN_SEPARATOR_STR);
    }
    raw.push(segment);
}

/// Returns the deepest real non-symlink ancestor directory inside `workspace_root`.
pub(super) fn existing_directory_within(path: &Path, workspace_root: &Path) -> Option<PathBuf> {
    let rel = strip_workspace_prefix(path, workspace_root)?;
    let mut best = if std::fs::symlink_metadata(workspace_root)
        .is_ok_and(|meta| meta.file_type().is_dir() && !meta.file_type().is_symlink())
    {
        workspace_root.to_path_buf()
    } else {
        return None;
    };
    let mut current = workspace_root.to_path_buf();
    for component in rel.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(piece) => {
                current.push(piece);
                match std::fs::symlink_metadata(&current) {
                    Ok(meta) if meta.file_type().is_dir() && !meta.file_type().is_symlink() => {
                        best.clone_from(&current);
                    }
                    _ => break,
                }
            }
            _ => break,
        }
    }
    Some(best)
}

/// Canonicalizes a directory path while preserving missing trailing components.
pub(super) fn normalize_directory(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut current = path;
    loop {
        if current.exists() {
            let mut result = canonicalize_or_keep(current.to_path_buf());
            for component in missing.into_iter().rev() {
                result.push(component);
            }
            return result;
        }
        let Some(name) = current.file_name() else {
            return clean_lexical(path);
        };
        missing.push(name.to_os_string());
        let Some(parent) = current.parent() else {
            return clean_lexical(path);
        };
        current = parent;
    }
}

/// Canonicalizes ancestors without following a symlink leaf entry.
pub(super) fn normalize_preserving_symlink_leaf(path: &Path) -> PathBuf {
    let mut trailing = Vec::new();
    let mut current = path;
    loop {
        match std::fs::symlink_metadata(current) {
            Ok(meta) if !meta.file_type().is_symlink() => {
                let mut result = canonicalize_or_keep(current.to_path_buf());
                for component in trailing.into_iter().rev() {
                    result.push(component);
                }
                return result;
            }
            Ok(_) | Err(_) => {
                let Some(name) = current.file_name() else {
                    return clean_lexical(path);
                };
                trailing.push(name.to_os_string());
                let Some(parent) = current.parent() else {
                    return clean_lexical(path);
                };
                current = parent;
            }
        }
    }
}

/// Resolves `.` and `..` lexically when no ancestor can be canonicalized.
fn clean_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
