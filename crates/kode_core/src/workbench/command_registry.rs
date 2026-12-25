// @author kongweiguang
#![deny(unsafe_code)]

//! Unified command registry driving palettes, menus, toolbars, and live keymap badges.
//!
//! Commands own only semantic metadata (`id`, `title_key`, `category_key`, `icon`, `when`,
//! `default_shortcut`). Rendered shortcut labels are resolved live from `EffectiveKeymap`
//! so keymap overrides propagate identically across Command Palette, menus, and toolbars.

use std::collections::BTreeMap;
use std::fmt;

use super::keymap::catalog::EffectiveKeymap;
use crate::services::{CommandId, ContextKeyService, ContextPredicate};

/// Declarative descriptor for one workbench or contributed command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    /// Stable namespaced identifier (e.g. `"editor.find"`).
    pub id: CommandId,
    /// Fluent i18n message key for the command title (e.g. `"commands.editor.find"`).
    pub title_key: String,
    /// Fallback display title used before localization lookup or when a key is missing.
    pub fallback_title: String,
    /// Fluent i18n message key for the command category.
    pub category_key: String,
    /// Fallback category label.
    pub fallback_category: String,
    /// Optional logical icon identifier.
    pub icon: Option<String>,
    /// Deterministic enablement predicate evaluated against `ContextKeyService`.
    pub when: ContextPredicate,
    /// Original `when` expression string for diagnostics/UI.
    pub when_source: String,
    /// Optional default shortcut hint used only when no `EffectiveKeymap` is attached.
    pub default_shortcut: Option<String>,
    /// Search keywords improving fuzzy discovery.
    pub keywords: Vec<String>,
}

/// One ranked entry projected for the Command Palette with a live shortcut badge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedPaletteEntry {
    /// Registered command descriptor.
    pub id: CommandId,
    /// Fluent title key.
    pub title_key: String,
    /// Fallback display title.
    pub fallback_title: String,
    /// Fluent category key.
    pub category_key: String,
    /// Fallback category label.
    pub fallback_category: String,
    /// Optional logical icon identifier.
    pub icon: Option<String>,
    /// Effective shortcut badge resolved from `EffectiveKeymap` (or default fallback).
    pub shortcut: String,
    /// Whether the command is currently enabled in `ContextKeyService`.
    pub enabled: bool,
    /// Deterministic relevance score (lower is better).
    pub score: u8,
}

/// One menu/toolbar projection entry built from the exact same command registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedMenuEntry {
    /// Stable command identifier.
    pub id: CommandId,
    /// Fluent title key.
    pub title_key: String,
    /// Fallback display title.
    pub fallback_title: String,
    /// Optional logical icon identifier.
    pub icon: Option<String>,
    /// Live shortcut badge resolved from `EffectiveKeymap`.
    pub shortcut: String,
    /// Current context enablement result.
    pub enabled: bool,
}

/// Errors raised when inserting invalid or duplicate commands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnifiedCommandError {
    /// Command identifier is empty or whitespace.
    EmptyId,
    /// Another command with the same identifier is already registered.
    DuplicateId(String),
}

impl fmt::Display for UnifiedCommandError {
    /// Formats a concise registration error message.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyId => formatter.write_str("command id must not be empty"),
            Self::DuplicateId(id) => write!(formatter, "duplicate command id '{id}'"),
        }
    }
}

impl std::error::Error for UnifiedCommandError {}

/// Single source of truth for command metadata across palette, menus, toolbars, and keymaps.
#[derive(Clone, Debug, Default)]
pub struct UnifiedCommandRegistry {
    commands: Vec<CommandSpec>,
    index: BTreeMap<String, usize>,
}

impl UnifiedCommandRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one validated command specification.
    pub fn register(&mut self, spec: CommandSpec) -> Result<(), UnifiedCommandError> {
        let id_str = spec.id.as_str().trim();
        if id_str.is_empty() {
            return Err(UnifiedCommandError::EmptyId);
        }
        if self.index.contains_key(id_str) {
            return Err(UnifiedCommandError::DuplicateId(id_str.to_owned()));
        }
        let slot = self.commands.len();
        self.index.insert(id_str.to_owned(), slot);
        self.commands.push(spec);
        Ok(())
    }

    /// Transactionally registers a batch of commands, failing without partial mutation.
    pub fn register_many(
        &mut self,
        specs: impl IntoIterator<Item = CommandSpec>,
    ) -> Result<(), UnifiedCommandError> {
        let batch: Vec<CommandSpec> = specs.into_iter().collect();
        let mut seen = BTreeMap::new();
        for spec in &batch {
            let id_str = spec.id.as_str().trim();
            if id_str.is_empty() {
                return Err(UnifiedCommandError::EmptyId);
            }
            if self.index.contains_key(id_str) || seen.insert(id_str, ()).is_some() {
                return Err(UnifiedCommandError::DuplicateId(id_str.to_owned()));
            }
        }
        for spec in batch {
            let slot = self.commands.len();
            self.index.insert(spec.id.as_str().to_owned(), slot);
            self.commands.push(spec);
        }
        Ok(())
    }

    /// Looks up a command specification by stable id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.index.get(id).and_then(|&slot| self.commands.get(slot))
    }

    /// Returns all registered commands in deterministic registration order.
    #[must_use]
    pub fn all(&self) -> &[CommandSpec] {
        &self.commands
    }

    /// Evaluates whether `id` is registered and enabled under `context`.
    #[must_use]
    pub fn is_enabled(&self, id: &str, context: &ContextKeyService) -> bool {
        self.get(id)
            .is_some_and(|spec| context.evaluate(&spec.when))
    }

    /// Projects ranked Command Palette entries with live shortcut badges from `keymap`.
    #[must_use]
    pub fn palette_entries(
        &self,
        context: &ContextKeyService,
        query: &str,
        keymap: Option<&EffectiveKeymap>,
        limit: usize,
    ) -> Vec<UnifiedPaletteEntry> {
        if limit == 0 {
            return Vec::new();
        }
        let needle = query.trim().to_lowercase();
        let mut results: Vec<(u8, usize, UnifiedPaletteEntry)> = self
            .commands
            .iter()
            .enumerate()
            .filter_map(|(order, spec)| {
                let score = match_score(spec, &needle)?;
                let shortcut = resolve_shortcut(spec, keymap);
                Some((
                    score,
                    order,
                    UnifiedPaletteEntry {
                        id: spec.id.clone(),
                        title_key: spec.title_key.clone(),
                        fallback_title: spec.fallback_title.clone(),
                        category_key: spec.category_key.clone(),
                        fallback_category: spec.fallback_category.clone(),
                        icon: spec.icon.clone(),
                        shortcut,
                        enabled: context.evaluate(&spec.when),
                        score,
                    },
                ))
            })
            .collect();
        results.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        results.truncate(limit);
        results.into_iter().map(|(_, _, entry)| entry).collect()
    }

    /// Projects menu or toolbar entries belonging to `category_key` with live shortcut badges.
    #[must_use]
    pub fn menu_entries(
        &self,
        category_key: &str,
        context: &ContextKeyService,
        keymap: Option<&EffectiveKeymap>,
    ) -> Vec<UnifiedMenuEntry> {
        self.commands
            .iter()
            .filter(|spec| spec.category_key == category_key)
            .map(|spec| UnifiedMenuEntry {
                id: spec.id.clone(),
                title_key: spec.title_key.clone(),
                fallback_title: spec.fallback_title.clone(),
                icon: spec.icon.clone(),
                shortcut: resolve_shortcut(spec, keymap),
                enabled: context.evaluate(&spec.when),
            })
            .collect()
    }
}

/// Resolves a live badge from `keymap`, falling back to `spec.default_shortcut` only when absent.
fn resolve_shortcut(spec: &CommandSpec, keymap: Option<&EffectiveKeymap>) -> String {
    if let Some(km) = keymap {
        return km.shortcut_for(spec.id.as_str()).unwrap_or("").to_owned();
    }
    spec.default_shortcut.clone().unwrap_or_default()
}

/// Scores exact, prefix, substring, keyword, and subsequence matches in stable bands.
fn match_score(spec: &CommandSpec, needle: &str) -> Option<u8> {
    if needle.is_empty() {
        return Some(6);
    }
    let id = spec.id.as_str().to_lowercase();
    let title = spec.fallback_title.to_lowercase();
    let cat = spec.fallback_category.to_lowercase();
    if id == needle || title == needle {
        Some(0)
    } else if id.starts_with(needle) || title.starts_with(needle) {
        Some(1)
    } else if id.contains(needle) || title.contains(needle) {
        Some(2)
    } else if cat.contains(needle)
        || spec
            .keywords
            .iter()
            .any(|kw| kw.to_lowercase().contains(needle))
    {
        Some(3)
    } else if is_subsequence(needle, &id) || is_subsequence(needle, &title) {
        Some(4)
    } else {
        None
    }
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    needle.chars().all(|ch| chars.any(|c| c == ch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::keymap::TargetOsProfile;
    use crate::workbench::keymap::catalog::parse_keymap_jsonc;

    /// Confirms palette and menu projections both read live shortcut overrides from `EffectiveKeymap`.
    #[test]
    fn projections_share_live_keymap_badges() {
        let mut reg = UnifiedCommandRegistry::new();
        reg.register(CommandSpec {
            id: CommandId::new("file.save"),
            title_key: "commands.file.save".to_owned(),
            fallback_title: "Save File".to_owned(),
            category_key: "commands.cat.file".to_owned(),
            fallback_category: "File".to_owned(),
            icon: Some("save".to_owned()),
            when: ContextPredicate::All(Vec::new()),
            when_source: String::new(),
            default_shortcut: Some("Ctrl+S".to_owned()),
            keywords: vec!["write".to_owned()],
        })
        .unwrap_or_else(|e| panic!("{e}"));

        let user = parse_keymap_jsonc(r#"[{ "key": "ctrl+alt+w", "command": "file.save" }]"#)
            .unwrap_or_else(|e| panic!("{e}"));
        let keymap = EffectiveKeymap::from_layers(&[], &user, &[], TargetOsProfile::Windows)
            .unwrap_or_else(|e| panic!("{e}"));
        let ctx = ContextKeyService::default();

        let palette = reg.palette_entries(&ctx, "save", Some(&keymap), 10);
        let menu = reg.menu_entries("commands.cat.file", &ctx, Some(&keymap));
        assert_eq!(palette[0].shortcut, "Ctrl+Alt+W");
        assert_eq!(menu[0].shortcut, "Ctrl+Alt+W");
    }
}
