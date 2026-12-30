// @author kongweiguang
#![deny(unsafe_code)]

//! Live projection of enabled plugin commands into the Command Palette.

use super::fuzzy_text::fuzzy_match_text;
use super::{QuickOpenItem, QuickOpenItemKind, QuickOpenMode, QuickOpenState};
use crate::icons::KodeIcon;
use crate::workbench_app::services::plugin_service::PluginServiceSnapshot;

impl QuickOpenState {
    /// Replaces cached live plugin command entries and refreshes open Command/All views.
    pub(crate) fn set_plugin_commands(&mut self, entries: Vec<PluginCommandEntry>) {
        self.plugin_commands = entries;
        if self.open && matches!(self.mode(), QuickOpenMode::Commands | QuickOpenMode::All) {
            self.refresh_results();
        }
    }
}

/// Appends matching enabled plugin commands onto the built-in Command Palette list.
pub(crate) fn merge_into_commands(
    items: &mut Vec<QuickOpenItem>,
    entries: &[PluginCommandEntry],
    query: &str,
    limit: usize,
) {
    let matches = build_plugin_command_items(entries, query, limit);
    for (_, item) in matches {
        if items.len() >= limit {
            break;
        }
        items.push(item);
    }
}

/// Lightweight owned entry cached on `QuickOpenState` for fast fuzzy palette filtering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginCommandEntry {
    pub(crate) plugin_id: String,
    pub(crate) command_id: String,
    pub(crate) title: String,
    pub(crate) category: String,
}

impl PluginCommandEntry {
    /// Projects every active command contribution from `snapshot`.
    #[must_use]
    pub(crate) fn from_snapshot(snapshot: &PluginServiceSnapshot) -> Vec<Self> {
        snapshot
            .contributions
            .commands
            .iter()
            .map(|cmd| Self {
                plugin_id: cmd.plugin_id.as_str().to_owned(),
                command_id: cmd.id.clone(),
                title: cmd.title.clone(),
                category: cmd.category.clone(),
            })
            .collect()
    }
}

/// Filters active plugin commands against `query` and returns ranked `QuickOpenItem` rows.
#[must_use]
pub(crate) fn build_plugin_command_items(
    entries: &[PluginCommandEntry],
    query: &str,
    limit: usize,
) -> Vec<(i32, QuickOpenItem)> {
    if limit == 0 || entries.is_empty() {
        return Vec::new();
    }
    let trimmed = query.trim();
    let mut out = Vec::new();
    for entry in entries {
        if trimmed.is_empty() {
            out.push((
                0,
                to_item(entry, Vec::new()),
            ));
            continue;
        }
        if let Some((score, positions)) = fuzzy_match_text(&entry.title, trimmed) {
            out.push((score + 100, to_item(entry, positions)));
            continue;
        }
        let cat = fuzzy_match_text(&entry.category, trimmed).map(|(s, _)| s);
        let id = fuzzy_match_text(&entry.command_id, trimmed).map(|(s, _)| s - 20);
        let pid = fuzzy_match_text(&entry.plugin_id, trimmed).map(|(s, _)| s - 30);
        if let Some(best) = cat.into_iter().chain(id).chain(pid).max() {
            out.push((best, to_item(entry, Vec::new())));
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    out.truncate(limit);
    out
}

fn to_item(entry: &PluginCommandEntry, match_positions: Vec<usize>) -> QuickOpenItem {
    QuickOpenItem {
        title: entry.title.clone(),
        subtitle: entry.category.clone(),
        badge: entry.plugin_id.clone(),
        icon: KodeIcon::Plugins.source(),
        match_positions,
        kind: QuickOpenItemKind::PluginCommand {
            plugin_id: entry.plugin_id.clone(),
            command_id: entry.command_id.clone(),
            title: entry.title.clone(),
        },
    }
}
