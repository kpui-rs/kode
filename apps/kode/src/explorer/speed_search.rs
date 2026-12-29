// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style Speed Search state and non-destructive tree expansion snapshotting.

/// Tracks active Speed Search query, matching paths, cursor index, and saved expansion state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpeedSearchState {
    active: bool,
    query: String,
    matches: Vec<String>,
    current_index: usize,
    saved_expanded: Option<Vec<String>>,
}

impl SpeedSearchState {
    /// Returns whether Speed Search is currently capturing keys in the Explorer tree.
    #[must_use]
    pub(crate) const fn is_active(&self) -> bool {
        self.active
    }

    /// Returns the current Speed Search query text.
    #[must_use]
    pub(crate) fn query(&self) -> &str {
        &self.query
    }

    /// Returns the ordered matching relative paths.
    #[must_use]
    pub(crate) fn matches(&self) -> &[String] {
        &self.matches
    }

    /// Returns the 0-based active match index.
    #[must_use]
    pub(crate) const fn current_index(&self) -> usize {
        self.current_index
    }

    /// Returns the currently highlighted match path, if any.
    #[must_use]
    pub(crate) fn current_path(&self) -> Option<&str> {
        self.matches.get(self.current_index).map(String::as_str)
    }

    /// Returns whether a pre-search expansion snapshot has already been captured.
    #[must_use]
    pub(crate) const fn has_saved_expanded(&self) -> bool {
        self.saved_expanded.is_some()
    }

    /// Snapshots `expanded_dirs` the first time a search or filter reveals collapsed subtrees.
    pub(crate) fn ensure_expansion_saved(&mut self, expanded_dirs: impl FnOnce() -> Vec<String>) {
        if self.saved_expanded.is_none() {
            self.saved_expanded = Some(expanded_dirs());
        }
    }

    /// Activates Speed Search (saving expanded state once) and appends `text`.
    pub(crate) fn push_text(
        &mut self,
        text: &str,
        expanded_dirs: impl FnOnce() -> Vec<String>,
    ) -> bool {
        let clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if clean.is_empty() {
            return false;
        }
        self.ensure_expansion_saved(expanded_dirs);
        self.active = true;
        self.query.push_str(&clean);
        self.current_index = 0;
        true
    }

    /// Removes the last character from the query; returns saved dirs when query becomes empty.
    pub(crate) fn pop_char(&mut self) -> (bool, Option<Vec<String>>) {
        if self.query.pop().is_none() {
            return (false, None);
        }
        self.current_index = 0;
        if self.query.is_empty() {
            let saved = self.clear();
            (true, saved)
        } else {
            (true, None)
        }
    }

    /// Replaces the current match list and keeps `current_index` within bounds.
    pub(crate) fn set_matches(&mut self, matches: Vec<String>) {
        self.matches = matches;
        if self.matches.is_empty() || self.current_index >= self.matches.len() {
            self.current_index = 0;
        }
    }

    /// Advances to the next match (wrapping around) and returns its path.
    pub(crate) fn next_match(&mut self) -> Option<&str> {
        if self.matches.is_empty() {
            return None;
        }
        self.current_index = (self.current_index + 1) % self.matches.len();
        self.current_path()
    }

    /// Moves to the previous match (wrapping around) and returns its path.
    pub(crate) fn prev_match(&mut self) -> Option<&str> {
        if self.matches.is_empty() {
            return None;
        }
        self.current_index = if self.current_index == 0 {
            self.matches.len() - 1
        } else {
            self.current_index - 1
        };
        self.current_path()
    }

    /// Clears Speed Search state and returns any expansion snapshot that should be restored.
    pub(crate) fn clear(&mut self) -> Option<Vec<String>> {
        self.active = false;
        self.query.clear();
        self.matches.clear();
        self.current_index = 0;
        self.saved_expanded.take()
    }
}

/// Returns true when a committed text fragment should automatically trigger Speed Search.
#[must_use]
pub(crate) fn should_trigger_speed_search(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    !first.is_control()
        && (first.is_alphanumeric() || matches!(first, '_' | '.' | '-' | '/'))
        && chars.all(|c| !c.is_control())
}

/// Collects matching workspace-relative paths from `candidates`, preferring basename hits.
#[must_use]
pub(crate) fn match_speed_search_paths(candidates: &[String], query: &str) -> Vec<String> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut name_hits = Vec::new();
    let mut path_hits = Vec::new();
    for path in candidates {
        if path.is_empty() {
            continue;
        }
        let leaf = path.rsplit('/').next().unwrap_or(path);
        if leaf.to_ascii_lowercase().contains(&needle) {
            name_hits.push(path.clone());
        } else if path.to_ascii_lowercase().contains(&needle) {
            path_hits.push(path.clone());
        }
    }
    name_hits.extend(path_hits);
    name_hits
}

impl super::ExplorerController {
    /// Returns a sorted snapshot of every currently expanded directory path.
    #[must_use]
    pub(crate) fn expanded_dirs(&self) -> Vec<String> {
        let mut expanded = Vec::new();
        for path in self.workspace.known_paths() {
            if self.workspace.entry(&path).is_some_and(|e| e.is_dir())
                && self.workspace.is_expanded(&path)
            {
                expanded.push(path);
            }
        }
        expanded.sort();
        expanded
    }

    /// Restores expansion state strictly to `saved`, collapsing any temporarily opened folders.
    pub(crate) fn restore_expanded_dirs(&mut self, saved: &[String]) {
        let saved_set: std::collections::BTreeSet<&str> =
            saved.iter().map(String::as_str).collect();
        let all_dirs: Vec<String> = self
            .workspace
            .known_paths()
            .into_iter()
            .filter(|p| !p.is_empty() && self.workspace.entry(p).is_some_and(|e| e.is_dir()))
            .collect();
        for dir in all_dirs {
            let should_expand = saved_set.contains(dir.as_str());
            if self.workspace.is_expanded(&dir) && !should_expand {
                let _ = self.workspace.collapse_dir(&dir);
            } else if !self.workspace.is_expanded(&dir) && should_expand {
                let _ = self.workspace.expand_dir(&dir);
            }
        }
        self.index_gen = self.index_gen.saturating_add(1);
    }

    /// Temporarily expands ancestors of matching paths so collapsed subtrees become selectable.
    pub(crate) fn reveal_matching_paths(
        &mut self,
        paths: &[String],
    ) -> Result<(), super::ExplorerError> {
        for path in paths {
            let normalized = path.trim().replace('\\', "/");
            let trimmed = normalized.trim_matches('/');
            if trimmed.is_empty() {
                continue;
            }
            let parts: Vec<&str> = trimmed.split('/').collect();
            let mut accum = String::new();
            for (idx, seg) in parts.iter().enumerate() {
                if !accum.is_empty() {
                    accum.push('/');
                }
                accum.push_str(seg);
                let is_ancestor = idx + 1 < parts.len();
                let is_dir = is_ancestor
                    || self
                        .workspace
                        .entry(&accum)
                        .is_some_and(|entry| entry.is_dir());
                if is_ancestor
                    && is_dir
                    && self.workspace.entry(&accum).is_some()
                    && !self.workspace.is_expanded(&accum)
                {
                    let _ = self.workspace.expand_dir(&accum);
                }
            }
        }
        self.index_gen = self.index_gen.saturating_add(1);
        let _ = self.refresh_quick_open();
        Ok(())
    }

    /// Collects workspace-relative paths including collapsed directories up to `limit` entries.
    #[must_use]
    pub(crate) fn index_paths_with_root(
        &self,
        workspace_root: &std::path::Path,
        limit: usize,
    ) -> Vec<String> {
        let mut set: std::collections::BTreeSet<String> = self
            .workspace
            .known_paths()
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect();
        if set.len() < limit {
            collect_disk_paths(workspace_root, workspace_root, limit, &mut set);
        }
        set.into_iter().collect()
    }

    /// Saves an expansion snapshot before temporary filter reveal without opening Speed Search.
    pub(crate) fn speed_search_save_expanded(&mut self, expanded: Vec<String>) {
        self.speed_search.ensure_expansion_saved(|| expanded);
    }

    /// Feeds committed text into IDEA Speed Search, temporarily revealing matching subtrees.
    pub(crate) fn speed_search_push(
        &mut self,
        text: &str,
        workspace_root: &std::path::Path,
    ) -> Option<String> {
        let saved = if self.speed_search.has_saved_expanded() {
            Vec::new()
        } else {
            self.expanded_dirs()
        };
        let changed = self.speed_search.push_text(text, || saved);
        if !changed {
            return None;
        }
        self.refresh_speed_search_matches(workspace_root)
    }

    /// Pops one char from Speed Search, restoring prior expansion when emptied.
    pub(crate) fn speed_search_pop(
        &mut self,
        workspace_root: &std::path::Path,
    ) -> (bool, Option<String>) {
        let (changed, saved) = self.speed_search.pop_char();
        if !changed {
            return (false, None);
        }
        if let Some(dirs) = saved {
            self.restore_expanded_dirs(&dirs);
            return (true, None);
        }
        (true, self.refresh_speed_search_matches(workspace_root))
    }

    /// Moves Speed Search highlight to the next (`forward=true`) or previous match.
    pub(crate) fn speed_search_step(&mut self, forward: bool) -> Option<String> {
        let target = if forward {
            self.speed_search.next_match()
        } else {
            self.speed_search.prev_match()
        }
        .map(str::to_owned);
        if let Some(path) = target.as_deref() {
            let _ = self.reveal_matching_paths(&[path.to_owned()]);
            self.selection.select_single(Some(path.to_owned()));
            self.index_gen = self.index_gen.saturating_add(1);
        }
        target
    }

    /// Cancels Speed Search and restores the tree's pre-search expansion snapshot.
    pub(crate) fn speed_search_clear(&mut self) -> bool {
        let was_active = self.speed_search.is_active();
        if let Some(saved) = self.speed_search.clear() {
            self.restore_expanded_dirs(&saved);
        }
        was_active
    }

    /// Returns read-only Speed Search state for overlay badge emission.
    #[must_use]
    pub(crate) const fn speed_search_state(&self) -> &SpeedSearchState {
        &self.speed_search
    }

    /// Recomputes matches against indexed paths and jumps to the first hit.
    fn refresh_speed_search_matches(
        &mut self,
        workspace_root: &std::path::Path,
    ) -> Option<String> {
        let candidates = self.index_paths_with_root(workspace_root, 4096);
        let hits = match_speed_search_paths(&candidates, self.speed_search.query());
        self.speed_search.set_matches(hits);
        let first = self.speed_search.current_path().map(str::to_owned);
        if let Some(path) = first.as_deref() {
            let _ = self.reveal_matching_paths(&[path.to_owned()]);
            self.selection.select_single(Some(path.to_owned()));
        }
        // Always bump `index_gen` so `REGION_LEFT` repaints even for zero-match queries.
        self.index_gen = self.index_gen.saturating_add(1);
        first
    }
}

/// Bounded recursive directory walk skipping heavy build/VCS dirs for collapsed subtree search.
fn collect_disk_paths(
    root: &std::path::Path,
    dir: &std::path::Path,
    limit: usize,
    out: &mut std::collections::BTreeSet<String>,
) {
    if out.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limit {
            break;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(name_str.as_ref(), ".git" | "target" | "node_modules" | ".hg") {
            continue;
        }
        let path = entry.path();
        if let Ok(rel) = path.strip_prefix(root) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if !rel_str.is_empty() {
                out.insert(rel_str);
            }
        }
        if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            collect_disk_paths(root, &path, limit, out);
        }
    }
}
