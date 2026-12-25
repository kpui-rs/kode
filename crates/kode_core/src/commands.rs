// @author kongweiguang
#![deny(unsafe_code)]

//! Typed action registry (`~300` built-in workbench actions across 7 domains) and
//! zero-allocation `WhenExpr` context evaluator.

mod catalog_a;
mod catalog_b;
mod catalog_c;
mod when;

#[cfg(test)]
mod tests;

pub use when::{WhenContext, WhenExpr, WhenParseError, when_may_overlap};

/// High-level functional domain grouping built-in workbench actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActionCategory {
    File,
    Editor,
    Search,
    Lsp,
    Git,
    View,
    Tools,
}

impl ActionCategory {
    /// Returns the short human-readable label displayed in Find Action rows.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Editor => "Editor",
            Self::Search => "Search",
            Self::Lsp => "LSP",
            Self::Git => "Git",
            Self::View => "View",
            Self::Tools => "Tools",
        }
    }
}

/// Static descriptor for one registered workbench action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionSpec {
    pub id: &'static str,
    pub category: ActionCategory,
    pub title: &'static str,
    pub keywords: &'static [&'static str],
    pub default_when: Option<&'static str>,
    pub icon: &'static str,
}

/// Returns the complete immutable slice of built-in actions spanning all 7 domains.
#[must_use]
pub fn builtin_actions() -> Vec<ActionSpec> {
    let mut actions = Vec::with_capacity(320);
    catalog_a::push_file_and_editor(&mut actions);
    catalog_b::push_search_lsp_git(&mut actions);
    catalog_c::push_view_and_tools(&mut actions);
    actions
}

/// Read-only lookup index over all built-in and optionally extended [`ActionSpec`] entries.
#[derive(Clone, Debug)]
pub struct ActionRegistry {
    specs: Vec<ActionSpec>,
}

impl Default for ActionRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ActionRegistry {
    /// Builds a registry populated with all built-in actions.
    #[must_use]
    pub fn new() -> Self {
        Self {
            specs: builtin_actions(),
        }
    }

    /// Returns all registered action descriptors in canonical order.
    #[must_use]
    pub fn all(&self) -> &[ActionSpec] {
        &self.specs
    }

    /// Looks up an action descriptor by exact dotted ID.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&ActionSpec> {
        self.specs.iter().find(|spec| spec.id == id)
    }

    /// Returns `true` when `id` names a known registered action.
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// Returns the number of registered actions in a single category.
    #[must_use]
    pub fn count_in_category(&self, category: ActionCategory) -> usize {
        self.specs
            .iter()
            .filter(|spec| spec.category == category)
            .count()
    }

    /// Total number of registered actions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.specs.len()
    }

    /// Returns `true` when the registry contains no actions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.specs.is_empty()
    }
}
