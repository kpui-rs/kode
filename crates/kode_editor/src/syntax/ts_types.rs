// @author kongweiguang
#![deny(unsafe_code)]

//! Safe public types for external `grammars/<lang>.dll` loading and incremental `tree-sitter` edits.

use std::path::{Path, PathBuf};

/// Maximum `TSLanguage` ABI version supported by vendored `tree-sitter 0.26.11`.
pub const TREE_SITTER_LANGUAGE_VERSION: u32 = 15;
/// Minimum compatible `TSLanguage` ABI version accepted by vendored `tree-sitter 0.26.11`.
pub const TREE_SITTER_MIN_COMPATIBLE_LANGUAGE_VERSION: u32 = 13;
/// Maximum byte span queried in one frame (matching Zed's `MAX_BYTES_TO_QUERY` budget).
pub const MAX_QUERY_RANGE_BYTES: usize = 16 * 1024;

/// Errors raised when loading or validating an external `grammars/<lang>.dll` pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrammarLoadError {
    /// Language identifier contains disallowed characters (must be `[a-z0-9_]+`).
    InvalidLanguageId(String),
    /// Resolved grammar path escaped the configured `grammars/` directory.
    PathEscape,
    /// Grammar DLL does not exist in `grammars/`.
    Missing(PathBuf),
    /// Host OS failed to load the DLL or resolve `tree_sitter_<lang>`.
    LoadFailed(String),
    /// Exported symbol returned a null `TSLanguage` pointer.
    NullLanguage,
    /// Grammar ABI version lies outside `min..=max` supported by the embedded runtime.
    IncompatibleAbi { got: u32, min: u32, max: u32 },
    /// Dynamic grammar loading is unavailable on this platform.
    UnsupportedPlatform,
}

/// Zero-based row/column coordinate matching C `TSPoint`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TsPoint {
    pub row: u32,
    pub column: u32,
}

/// Incremental edit descriptor matching C `TSInputEdit`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TsInputEdit {
    pub start_byte: u32,
    pub old_end_byte: u32,
    pub new_end_byte: u32,
    pub start_point: TsPoint,
    pub old_end_point: TsPoint,
    pub new_end_point: TsPoint,
}

/// Validates and confines `<grammars_dir>/<lang>.dll` so symlinks or `..` cannot escape.
pub fn confine_grammar_dll_path(
    grammars_dir: &Path,
    lang_id: &str,
) -> Result<PathBuf, GrammarLoadError> {
    if lang_id.is_empty()
        || !lang_id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(GrammarLoadError::InvalidLanguageId(lang_id.to_owned()));
    }
    let candidate = grammars_dir.join(format!("{lang_id}.dll"));
    if !candidate.exists() {
        return Err(GrammarLoadError::Missing(candidate));
    }
    let canon_dir = std::fs::canonicalize(grammars_dir)
        .map_err(|err| GrammarLoadError::LoadFailed(err.to_string()))?;
    let canon_file = std::fs::canonicalize(&candidate)
        .map_err(|err| GrammarLoadError::LoadFailed(err.to_string()))?;
    if !canon_file.starts_with(&canon_dir) {
        return Err(GrammarLoadError::PathEscape);
    }
    Ok(canon_file)
}
