// @author kongweiguang
#![deny(unsafe_code)]

//! Revision-tagged highlight chunks, chunk editing, and the bounded UI-side LRU cache.

mod cache;
mod edit;
pub(crate) mod types;

pub(crate) use cache::HighlightCache;
pub(crate) use types::{
    ChunkAcceptance, HighlightChunk, HighlightLine, MAX_SYNTAX_DOCUMENT_BYTES, SyntaxEngineKind,
    SyntaxHighlightJob,
};

#[cfg(test)]
#[path = "highlight_tests.rs"]
mod tests;
