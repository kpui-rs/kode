// @author kongweiguang
#![deny(unsafe_code)]

//! Deterministic fuzzy-prefix command palette over the frozen public registry.

use crate::services::{CommandId, CommandMetadata, CommandRegistry};

/// One command and its stable relevance score in a palette query.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CommandPaletteItem {
    metadata: CommandMetadata,
    score: u8,
}

impl CommandPaletteItem {
    /// Returns the registered command metadata.
    #[must_use]
    pub const fn metadata(&self) -> &CommandMetadata {
        &self.metadata
    }

    /// Returns the deterministic relevance band; lower scores rank first.
    #[must_use]
    pub const fn score(&self) -> u8 {
        self.score
    }
}

/// Read-only result for the current command palette query.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CommandPaletteView {
    query: String,
    items: Vec<CommandPaletteItem>,
}

impl CommandPaletteView {
    /// Returns the normalized query text.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Returns ranked commands in deterministic order.
    #[must_use]
    pub fn items(&self) -> &[CommandPaletteItem] {
        &self.items
    }
}

/// Builds a bounded palette view without invoking command callbacks.
#[derive(Clone, Copy, Debug, Default)]
pub struct CommandPalette;

impl CommandPalette {
    /// Ranks built-in and contributed commands from the shared command registry.
    #[must_use]
    pub fn query(
        &self,
        registry: &CommandRegistry,
        query: &str,
        limit: usize,
    ) -> CommandPaletteView {
        let normalized = query.trim().to_lowercase();
        let mut items: Vec<_> = registry
            .list()
            .into_iter()
            .filter_map(|metadata| {
                let score = relevance(&metadata, &normalized)?;
                Some(CommandPaletteItem { metadata, score })
            })
            .collect();
        items.sort_by(|left, right| {
            left.score
                .cmp(&right.score)
                .then_with(|| left.metadata.id.cmp(&right.metadata.id))
        });
        items.truncate(limit.min(512));
        CommandPaletteView {
            query: normalized,
            items,
        }
    }
}

/// Scores exact, prefix, substring, then ordered-subsequence matches in stable bands.
fn relevance(metadata: &CommandMetadata, query: &str) -> Option<u8> {
    if query.is_empty() {
        return Some(5);
    }
    let id = metadata.id.as_str().to_lowercase();
    let title = metadata.title.to_lowercase();
    if id == query {
        Some(0)
    } else if title == query {
        Some(1)
    } else if id.starts_with(query) {
        Some(2)
    } else if title.starts_with(query) {
        Some(3)
    } else if id.contains(query) || title.contains(query) {
        Some(4)
    } else if is_subsequence(query, &id) || is_subsequence(query, &title) {
        Some(5)
    } else {
        None
    }
}

/// Matches query characters in order without requiring contiguous spelling.
fn is_subsequence(query: &str, candidate: &str) -> bool {
    let mut characters = candidate.chars();
    query
        .chars()
        .all(|target| characters.any(|character| character == target))
}

/// Convenience helper for constructing a stable command id in tests and integrations.
#[must_use]
pub fn command_id(value: impl Into<String>) -> CommandId {
    CommandId::new(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{CommandDefinition, ContextPredicate, OwnerId};

    /// Confirms palette results rank ids and titles while remaining callback-free.
    #[test]
    fn command_palette_ranks_registered_commands_deterministically() {
        let registry = CommandRegistry::default();
        let definitions = vec![
            CommandDefinition::new(
                CommandId::new("editor.saveAll"),
                "Save All",
                ContextPredicate::All(Vec::new()),
                |_| Ok(()),
            ),
            CommandDefinition::new(
                CommandId::new("editor.save"),
                "Save File",
                ContextPredicate::All(Vec::new()),
                |_| Ok(()),
            ),
        ];
        let lease = registry
            .register_namespace("editor", OwnerId::new(1), definitions)
            .unwrap_or_else(|error| panic!("unexpected command registration error: {error:?}"));
        let view = CommandPalette.query(&registry, "SAVE", 10);
        assert_eq!(view.items().len(), 2);
        assert_eq!(view.items()[0].metadata().id.as_str(), "editor.save");
        let fuzzy = CommandPalette.query(&registry, "sall", 10);
        assert_eq!(fuzzy.items().len(), 1);
        assert_eq!(fuzzy.items()[0].metadata().id.as_str(), "editor.saveAll");
        drop(lease);
    }
}
