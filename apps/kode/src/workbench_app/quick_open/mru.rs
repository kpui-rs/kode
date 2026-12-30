// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded MRU tracking for Quick Open recent files (`QO-05`) and Command Palette (`CP-04`).

use kpui::kit::mru_list::MruCycleTracker;

use super::{QuickOpenItem, QuickOpenItemKind};

/// Maximum retained MRU entries for files and commands inside Quick Open.
pub(crate) const MAX_QUICK_OPEN_MRU: usize = 32;

/// Tracks most-recently-opened file paths and most-recently-executed command IDs.
///
/// Delegates bounded MRU promotion, deduplication, and ordering state to
/// `kpui::kit::mru_list::MruCycleTracker` rather than maintaining a parallel list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuickOpenMru {
    files: MruCycleTracker<String>,
    commands: MruCycleTracker<String>,
}

impl Default for QuickOpenMru {
    fn default() -> Self {
        Self {
            files: MruCycleTracker::new(MAX_QUICK_OPEN_MRU),
            commands: MruCycleTracker::new(MAX_QUICK_OPEN_MRU),
        }
    }
}

impl QuickOpenMru {
    /// Promotes `path` to the front of recent files (normalized with `/` separators).
    pub(crate) fn record_file(&mut self, path: &str) {
        let normalized = path.replace('\\', "/");
        if normalized.is_empty() {
            return;
        }
        self.files.touch(normalized);
    }

    /// Removes `path` from the tracked recent-files list (used by `Delete` in Recent Files).
    pub(crate) fn remove_file(&mut self, path: &str) {
        let normalized = kode_core::strip_verbatim_prefix(path).replace('\\', "/");
        if !normalized.is_empty() {
            self.files.remove(&normalized);
        }
    }

    /// Returns tracked recent file paths ordered from most-recently-visited to oldest.
    #[must_use]
    pub(crate) fn ordered_files(&self) -> &[String] {
        self.files.ordered()
    }

    /// Promotes `id` to the front of recent commands.
    pub(crate) fn record_command(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        self.commands.touch(id.to_owned());
    }

    /// Returns a stable priority rank for a file path (`0` = newest MRU, `usize::MAX` = not recent).
    #[must_use]
    pub(crate) fn file_rank(&self, path: &str) -> usize {
        let normalized = path.replace('\\', "/");
        self.files
            .ordered()
            .iter()
            .position(|entry| entry == &normalized)
            .unwrap_or(usize::MAX)
    }

    /// Returns a stable priority rank for a command ID (`0` = newest MRU, `usize::MAX` = not recent).
    #[must_use]
    pub(crate) fn command_rank(&self, id: &str) -> usize {
        self.commands
            .ordered()
            .iter()
            .position(|entry| entry == id)
            .unwrap_or(usize::MAX)
    }

    /// Reorders `items` stably so recent files appear ahead of unvisited files.
    pub(crate) fn sort_file_items(&self, items: &mut [QuickOpenItem]) {
        if self.files.ordered().is_empty() {
            return;
        }
        items.sort_by_key(|item| match &item.kind {
            QuickOpenItemKind::File { path } => self.file_rank(path),
            _ => usize::MAX,
        });
    }

    /// Reorders `items` stably so recently executed commands appear ahead of others.
    pub(crate) fn sort_command_items(&self, items: &mut [QuickOpenItem]) {
        if self.commands.ordered().is_empty() {
            return;
        }
        items.sort_by_key(|item| match &item.kind {
            QuickOpenItemKind::Command { id, .. } => self.command_rank(id),
            QuickOpenItemKind::PluginCommand { command_id, .. } => self.command_rank(command_id),
            _ => usize::MAX,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::KodeIcon;
    use crate::workbench_app::quick_open::QuickOpenAction;

    fn file_item(path: &str) -> QuickOpenItem {
        QuickOpenItem {
            title: path.to_owned(),
            subtitle: String::new(),
            badge: String::new(),
            icon: KodeIcon::File.source(),
            match_positions: Vec::new(),
            kind: QuickOpenItemKind::File { path: path.to_owned() },
        }
    }

    fn cmd_item(id: &'static str) -> QuickOpenItem {
        QuickOpenItem {
            title: id.to_owned(),
            subtitle: String::new(),
            badge: String::new(),
            icon: KodeIcon::Keyboard.source(),
            match_positions: Vec::new(),
            kind: QuickOpenItemKind::Command {
                id,
                action: QuickOpenAction::SetThemeDark,
            },
        }
    }

    #[test]
    fn mru_orders_recent_files_and_commands_stably_and_normalizes_slashes() {
        let mut mru = QuickOpenMru::default();
        mru.record_file("src\\main.rs");
        mru.record_file("src/lib.rs");
        let mut files = vec![file_item("a.rs"), file_item("src/main.rs"), file_item("src/lib.rs"), file_item("b.rs")];
        mru.sort_file_items(&mut files);
        let ordered: Vec<&str> = files.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(ordered, vec!["src/lib.rs", "src/main.rs", "a.rs", "b.rs"]);

        mru.record_command("kode.settings");
        mru.record_command("kode.search");
        let mut cmds = vec![cmd_item("kode.a"), cmd_item("kode.settings"), cmd_item("kode.search")];
        mru.sort_command_items(&mut cmds);
        let ordered_cmds: Vec<&str> = cmds.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(ordered_cmds, vec!["kode.search", "kode.settings", "kode.a"]);
    }
}
