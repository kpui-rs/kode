// @author kongweiguang

//! Self-built language definitions, bounded hybrid-DFA compilation, snippets, and syntax adapters.

mod budget;
mod builtins;
mod engine;
mod model;
mod registry;
mod snippets;
mod validation;

#[cfg(test)]
mod tests;

pub use budget::workspace_cache_bytes;
pub use engine::GrammarEngine;
pub use model::{
    GrammarError, GrammarMode, GrammarState, LanguageDefinition, MAX_CONCURRENT_COMPILATIONS,
    MAX_DEFINITION_BYTES, MAX_DFA_CACHE_BYTES, MAX_GRAMMAR_MATCHERS, MAX_GRAMMAR_MODES,
    MAX_MODE_STACK_DEPTH, MAX_NFA_BYTES, MAX_PATTERN_BYTES, MAX_REGEX_NESTING,
    MAX_WORKSPACE_GRAMMAR_CACHE_BYTES, MatcherDefinition, ModeAction, SemanticRole, SemanticToken,
    SyntaxProvider, SyntaxProviderAdapter, TokenizeReport,
};
pub use registry::GrammarRegistry;
pub use snippets::{Snippet, SnippetEngine, SnippetExpansion, SnippetVariables, Tabstop};
