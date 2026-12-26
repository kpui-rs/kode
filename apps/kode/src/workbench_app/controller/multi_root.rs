// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-root `.code-workspace` state, Explorer root entries, and cross-root search (`EX-C04`).

use std::fs;
use std::path::Path;

use kode_core::search::SearchHit;
use kode_core::workspace::{MultiRootWorkspace, WorkspaceRootFolder};

use super::KodeWorkbench;

const MAX_MULTI_ROOT_HITS: usize = 200;
const MAX_MULTI_ROOT_FILE_BYTES: u64 = 512 * 1024;

impl KodeWorkbench {
    /// Stores the parsed `.code-workspace` manifest for Explorer and cross-root search.
    pub(crate) fn attach_multi_root(&mut self, manifest: MultiRootWorkspace) {
        self.w8.multi_root = Some(manifest);
    }

    /// Returns all attached workspace root folders when a multi-root manifest is loaded.
    #[must_use]
    pub(crate) fn multi_root_folders(&self) -> &[WorkspaceRootFolder] {
        self.w8
            .multi_root
            .as_ref()
            .map_or(&[], |m| m.folders.as_slice())
    }

    /// Returns secondary root folder descriptors (`(display_name, abs_path)`) for Explorer chrome.
    #[must_use]
    pub(crate) fn secondary_workspace_roots(&self) -> Vec<(String, String)> {
        let folders = self.multi_root_folders();
        if folders.len() < 2 {
            return Vec::new();
        }
        folders
            .iter()
            .skip(1)
            .filter(|f| f.resolved_path.is_dir())
            .map(|f| {
                (
                    f.display_name.clone(),
                    f.resolved_path.to_string_lossy().into_owned(),
                )
            })
            .collect()
    }

    /// Searches across root folders of an attached multi-root `.code-workspace`.
    #[must_use]
    pub(crate) fn search_multi_root_sync(
        &self,
        pattern: &str,
        case_sensitive: bool,
        start_root_index: usize,
    ) -> Vec<SearchHit> {
        let needle = pattern.trim();
        if needle.is_empty() {
            return Vec::new();
        }
        let folders = self.multi_root_folders();
        if folders.is_empty() {
            return Vec::new();
        }
        let needle_cmp = if case_sensitive {
            needle.to_owned()
        } else {
            needle.to_ascii_lowercase()
        };
        let mut hits = Vec::new();
        for folder in folders.iter().skip(start_root_index) {
            if !folder.resolved_path.is_dir() || hits.len() >= MAX_MULTI_ROOT_HITS {
                continue;
            }
            walk_search_root(
                &folder.resolved_path,
                &folder.resolved_path,
                &folder.display_name,
                &needle_cmp,
                case_sensitive,
                &mut hits,
            );
        }
        hits
    }
}

fn walk_search_root(
    base: &Path,
    dir: &Path,
    root_label: &str,
    needle_cmp: &str,
    case_sensitive: bool,
    hits: &mut Vec<SearchHit>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if hits.len() >= MAX_MULTI_ROOT_HITS {
            return;
        }
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".git" || name_str == "target" || name_str == "node_modules" {
            continue;
        }
        if path.is_dir() {
            walk_search_root(base, &path, root_label, needle_cmp, case_sensitive, hits);
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_MULTI_ROOT_FILE_BYTES {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let rel = path
            .strip_prefix(base)
            .map_or_else(|_| name_str.into_owned(), |p| p.to_string_lossy().replace('\\', "/"));
        let display_path = format!("{root_label}/{rel}");
        for (idx, line) in text.lines().enumerate() {
            let col_opt = if case_sensitive {
                line.find(needle_cmp)
            } else {
                line.to_ascii_lowercase().find(needle_cmp)
            };
            if let Some(byte_col) = col_opt {
                hits.push(SearchHit {
                    path: display_path.clone(),
                    line: idx as u64 + 1,
                    column: byte_col as u64 + 1,
                    matched_text: needle_cmp.to_owned(),
                    snippet: std::sync::Arc::<str>::from(line),
                    snippet_match_bytes: byte_col..byte_col.saturating_add(needle_cmp.len()),
                });
                if hits.len() >= MAX_MULTI_ROOT_HITS {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_root_code_workspace_surfaces_all_roots_and_searches_across_both() {
        let dir = std::env::temp_dir().join(format!(
            "kode-p77a-multiroot-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&dir);
        let pkg_a = dir.join("pkg-a");
        let pkg_b = dir.join("pkg-b");
        let _ = fs::create_dir_all(&pkg_a);
        let _ = fs::create_dir_all(&pkg_b);
        let _ = fs::write(pkg_a.join("a.rs"), "pub fn SHARED_TOKEN_A() {}\n");
        let _ = fs::write(pkg_b.join("b.rs"), "pub fn SHARED_TOKEN_B() {}\n");
        let ws_file = dir.join("demo.code-workspace");
        let _ = fs::write(
            &ws_file,
            "{\"folders\":[{\"path\":\"pkg-a\",\"name\":\"PkgA\"},{\"path\":\"pkg-b\",\"name\":\"PkgB\"}]}\n",
        );
        let manifest = MultiRootWorkspace::load(&ws_file).unwrap_or_else(|e| panic!("{e}"));
        let mut wb = KodeWorkbench::new_skeleton(&pkg_a).unwrap_or_else(|e| panic!("{e}"));
        wb.attach_multi_root(manifest);

        assert_eq!(wb.multi_root_folders().len(), 2);
        let secondary = wb.secondary_workspace_roots();
        assert_eq!(secondary.len(), 1);
        assert_eq!(secondary[0].0, "PkgB");

        let hits = wb.search_multi_root_sync("SHARED_TOKEN", true, 0);
        assert_eq!(hits.len(), 2, "expected hits from both roots: {hits:?}");
        assert!(hits.iter().any(|h| h.path == "PkgA/a.rs"));
        assert!(hits.iter().any(|h| h.path == "PkgB/b.rs"));
        let _ = fs::remove_dir_all(&dir);
    }
}
