// @author kongweiguang
#![allow(
    unsafe_code,
    reason = "Confined single-file FFI boundary for vendored tree-sitter C runtime and Win32 LoadLibraryW grammar packs"
)]

//! Confined FFI bridge to the vendored MIT `tree-sitter 0.26.11` C runtime and lazy Win32
//! `grammars/<lang>.dll` loader with strict path confinement and ABI validation.

use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;

use super::query_map::capture_to_token_kind;
pub use super::ts_types::{
    GrammarLoadError, MAX_QUERY_RANGE_BYTES, TREE_SITTER_LANGUAGE_VERSION,
    TREE_SITTER_MIN_COMPATIBLE_LANGUAGE_VERSION, TsInputEdit, TsPoint, confine_grammar_dll_path,
};
use crate::HighlightSpan;

#[repr(C)] struct TSLanguage { _private: [u8; 0] }
#[repr(C)] struct TSParser { _private: [u8; 0] }
#[repr(C)] struct TSTree { _private: [u8; 0] }
#[repr(C)] struct TSQuery { _private: [u8; 0] }
#[repr(C)] struct TSQueryCursor { _private: [u8; 0] }

#[repr(C)]
#[derive(Clone, Copy)]
struct TSNode {
    context: [u32; 4],
    id: *const c_void,
    tree: *const TSTree,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TSQueryCapture {
    node: TSNode,
    index: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TSQueryMatch {
    id: u32,
    pattern_index: u16,
    capture_count: u16,
    captures: *const TSQueryCapture,
}

unsafe extern "C" {
    fn ts_parser_new() -> *mut TSParser;
    fn ts_parser_delete(parser: *mut TSParser);
    fn ts_parser_set_language(parser: *mut TSParser, language: *const TSLanguage) -> bool;
    fn ts_parser_parse_string(
        parser: *mut TSParser,
        old_tree: *const TSTree,
        string: *const c_char,
        length: u32,
    ) -> *mut TSTree;
    fn ts_tree_delete(tree: *mut TSTree);
    fn ts_tree_edit(tree: *mut TSTree, edit: *const TsInputEdit);
    fn ts_tree_root_node(tree: *const TSTree) -> TSNode;
    fn ts_node_start_byte(node: TSNode) -> u32;
    fn ts_node_end_byte(node: TSNode) -> u32;
    fn ts_language_abi_version(language: *const TSLanguage) -> u32;
    fn ts_query_new(
        language: *const TSLanguage,
        source: *const c_char,
        source_len: u32,
        error_offset: *mut u32,
        error_type: *mut u32,
    ) -> *mut TSQuery;
    fn ts_query_delete(query: *mut TSQuery);
    fn ts_query_capture_count(query: *const TSQuery) -> u32;
    fn ts_query_capture_name_for_id(
        query: *const TSQuery,
        index: u32,
        length: *mut u32,
    ) -> *const c_char;
    fn ts_query_cursor_new() -> *mut TSQueryCursor;
    fn ts_query_cursor_delete(cursor: *mut TSQueryCursor);
    fn ts_query_cursor_set_byte_range(
        cursor: *mut TSQueryCursor,
        start_byte: u32,
        end_byte: u32,
    ) -> bool;
    fn ts_query_cursor_exec(cursor: *mut TSQueryCursor, query: *const TSQuery, node: TSNode);
    fn ts_query_cursor_next_capture(
        cursor: *mut TSQueryCursor,
        match_out: *mut TSQueryMatch,
        capture_index: *mut u32,
    ) -> bool;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
    fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
    fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
}

/// RAII handle keeping the loaded DLL resident strictly longer than all derived C objects.
struct SharedLibrary {
    #[cfg(windows)]
    module: *mut c_void,
    language: *const TSLanguage,
    abi_version: u32,
}

// SAFETY: Loaded tree-sitter grammar tables are immutable static read-only data; the module
// handle is freed once in `Drop` when the final `Arc` reference leaves scope.
unsafe impl Send for SharedLibrary {}
// SAFETY: Immutable language tables can be shared concurrently across parser instances.
unsafe impl Sync for SharedLibrary {}

impl Drop for SharedLibrary {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.module.is_null() {
            // SAFETY: `self.module` came from `LoadLibraryW` and drops after all `Arc` owners.
            unsafe {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}

/// Loaded, ABI-validated external grammar paired with an optional compiled `.scm` query.
pub struct LoadedGrammar {
    library: Arc<SharedLibrary>,
    query: Option<NonNull<TSQuery>>,
    capture_tokens: Vec<Option<u16>>,
    query_error: Option<(u32, u32)>,
}

impl std::fmt::Debug for LoadedGrammar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedGrammar")
            .field("abi_version", &self.library.abi_version)
            .field("has_query", &self.query.is_some())
            .field("query_error", &self.query_error)
            .finish()
    }
}

// SAFETY: `TSQuery` is immutable after `ts_query_new` and only freed on final `Drop`.
unsafe impl Send for LoadedGrammar {}
// SAFETY: `ts_query_cursor_exec` reads `TSQuery` without mutating it.
unsafe impl Sync for LoadedGrammar {}

impl Drop for LoadedGrammar {
    fn drop(&mut self) {
        if let Some(query) = self.query.take() {
            // SAFETY: `query` was returned by `ts_query_new` and is freed before `self.library`.
            unsafe {
                ts_query_delete(query.as_ptr());
            }
        }
    }
}

impl LoadedGrammar {
    /// Loads `<grammars_dir>/<lang_id>.dll`, validates its ABI version, and compiles `scm_source`.
    pub fn load(
        grammars_dir: &Path,
        lang_id: &str,
        scm_source: Option<&str>,
    ) -> Result<Self, GrammarLoadError> {
        let dll_path = confine_grammar_dll_path(grammars_dir, lang_id)?;
        let library = Arc::new(load_library_and_language(&dll_path, lang_id)?);
        let (query, capture_tokens, query_error) = match scm_source {
            Some(src) => match compile_query(library.language, src) {
                Ok((q, map)) => (Some(q), map, None),
                Err(err) => (None, Vec::new(), Some(err)),
            },
            None => (None, Vec::new(), None),
        };
        Ok(Self {
            library,
            query,
            capture_tokens,
            query_error,
        })
    }

    /// Returns whether an external `.scm` highlight query compiled cleanly against this grammar.
    #[must_use]
    pub const fn has_query(&self) -> bool {
        self.query.is_some()
    }

    /// Returns `(byte_offset, ts_query_error_code)` when `.scm` query compilation failed.
    #[must_use]
    pub const fn query_error(&self) -> Option<(u32, u32)> {
        self.query_error
    }

    /// Returns the validated ABI version reported by `ts_language_abi_version`.
    #[must_use]
    pub fn abi_version(&self) -> u32 {
        self.library.abi_version
    }

    /// Opens a fresh incremental `TsDocument` bound to this grammar.
    #[must_use]
    pub fn new_document(&self) -> Option<TsDocument> {
        // SAFETY: `ts_parser_new` allocates an independent parser instance.
        let raw_parser = unsafe { ts_parser_new() };
        let parser = NonNull::new(raw_parser)?;
        // SAFETY: `parser` is non-null and `self.library.language` is ABI-validated and pinned by `Arc`.
        let ok = unsafe { ts_parser_set_language(parser.as_ptr(), self.library.language) };
        if !ok {
            // SAFETY: `parser` failed setup and has no other owner.
            unsafe { ts_parser_delete(parser.as_ptr()) };
            return None;
        }
        Some(TsDocument {
            _library: Arc::clone(&self.library),
            parser,
            tree: None,
        })
    }

    /// Queries highlight captures intersecting `[range_start..range_end)` (clamped to `16 KiB`).
    #[must_use]
    pub fn query_spans(
        &self,
        doc: &TsDocument,
        range_start: usize,
        range_end: usize,
    ) -> Vec<HighlightSpan> {
        let (Some(query), Some(tree)) = (self.query, doc.tree) else {
            return Vec::new();
        };
        let end = range_end.min(range_start.saturating_add(MAX_QUERY_RANGE_BYTES));
        if end <= range_start {
            return Vec::new();
        }
        let (Ok(start_u32), Ok(end_u32)) = (u32::try_from(range_start), u32::try_from(end)) else {
            return Vec::new();
        };
        // SAFETY: `ts_query_cursor_new` allocates a cursor deleted before return.
        let cursor_ptr = unsafe { ts_query_cursor_new() };
        let Some(cursor) = NonNull::new(cursor_ptr) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // SAFETY: `cursor`, `query`, and `tree` are valid non-null C handles pinned for this call.
        unsafe {
            let _ = ts_query_cursor_set_byte_range(cursor.as_ptr(), start_u32, end_u32);
            let root = ts_tree_root_node(tree.as_ptr());
            ts_query_cursor_exec(cursor.as_ptr(), query.as_ptr(), root);
            let mut matched = TSQueryMatch {
                id: 0,
                pattern_index: 0,
                capture_count: 0,
                captures: std::ptr::null(),
            };
            let mut cap_idx = 0u32;
            while ts_query_cursor_next_capture(cursor.as_ptr(), &mut matched, &mut cap_idx) {
                let idx = cap_idx as usize;
                if matched.captures.is_null() || idx >= usize::from(matched.capture_count) {
                    continue;
                }
                let capture = *matched.captures.add(idx);
                let Some(token_kind) = self.capture_tokens.get(capture.index as usize).copied().flatten() else {
                    continue;
                };
                let s = ts_node_start_byte(capture.node);
                let e = ts_node_end_byte(capture.node);
                if e > s {
                    out.push(HighlightSpan::new(s, e, token_kind, 0));
                }
            }
            ts_query_cursor_delete(cursor.as_ptr());
        }
        out
    }
}

/// Incremental `tree-sitter` parser and syntax tree retaining the owning grammar DLL.
pub struct TsDocument {
    _library: Arc<SharedLibrary>,
    parser: NonNull<TSParser>,
    tree: Option<NonNull<TSTree>>,
}

impl std::fmt::Debug for TsDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TsDocument")
            .field("has_tree", &self.tree.is_some())
            .finish()
    }
}

// SAFETY: `TsDocument` exclusively owns its `TSParser` and `TSTree`.
unsafe impl Send for TsDocument {}

impl Drop for TsDocument {
    fn drop(&mut self) {
        if let Some(tree) = self.tree.take() {
            // SAFETY: `tree` is exclusively owned by `self` and deleted before `parser` and `_library`.
            unsafe {
                ts_tree_delete(tree.as_ptr());
            }
        }
        // SAFETY: `self.parser` is exclusively owned by `self` and deleted before `_library`.
        unsafe {
            ts_parser_delete(self.parser.as_ptr());
        }
    }
}

impl TsDocument {
    /// Parses (or incrementally re-parses when a prior edited tree exists) UTF-8 `source`.
    pub fn parse(&mut self, source: &str) -> bool {
        let Ok(len) = u32::try_from(source.len()) else {
            return false;
        };
        let old_ptr = self
            .tree
            .map_or(std::ptr::null(), |tree| tree.as_ptr().cast_const());
        // SAFETY: `self.parser` is valid, `old_ptr` is null or owned, and `source` covers `len` bytes.
        let new_ptr = unsafe {
            ts_parser_parse_string(
                self.parser.as_ptr(),
                old_ptr,
                source.as_ptr().cast::<c_char>(),
                len,
            )
        };
        let Some(new_tree) = NonNull::new(new_ptr) else {
            return false;
        };
        if let Some(prev) = self.tree.replace(new_tree) {
            // SAFETY: `prev` was replaced and is no longer referenced.
            unsafe {
                ts_tree_delete(prev.as_ptr());
            }
        }
        true
    }

    /// Applies an incremental edit to the retained syntax tree prior to the next `parse`.
    pub fn edit(&mut self, edit: TsInputEdit) {
        if let Some(tree) = self.tree {
            // SAFETY: `tree` is exclusively owned and `edit` is a valid `TSInputEdit` struct.
            unsafe {
                ts_tree_edit(tree.as_ptr(), &edit);
            }
        }
    }

    /// Reports whether the document currently holds a parsed syntax tree.
    #[must_use]
    pub const fn has_tree(&self) -> bool {
        self.tree.is_some()
    }
}

#[cfg(windows)]
fn load_library_and_language(
    dll_path: &Path,
    lang_id: &str,
) -> Result<SharedLibrary, GrammarLoadError> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dll_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 path already confined to `grammars_dir`.
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    if module.is_null() {
        return Err(GrammarLoadError::LoadFailed(format!(
            "LoadLibraryW failed for {}",
            dll_path.display()
        )));
    }
    let symbol = CString::new(format!("tree_sitter_{lang_id}"))
        .map_err(|err| GrammarLoadError::LoadFailed(err.to_string()))?;
    // SAFETY: `module` is valid and `symbol` is a NUL-terminated ASCII identifier.
    let proc = unsafe { GetProcAddress(module, symbol.as_ptr()) };
    if proc.is_null() {
        // SAFETY: `module` was loaded above and must be released on lookup failure.
        unsafe {
            let _ = FreeLibrary(module);
        }
        return Err(GrammarLoadError::LoadFailed(format!(
            "missing exported symbol tree_sitter_{lang_id}"
        )));
    }
    // SAFETY: Tree-sitter grammar DLLs export `const TSLanguage *tree_sitter_<lang>(void)`.
    let ctor: unsafe extern "C" fn() -> *const TSLanguage = unsafe { std::mem::transmute(proc) };
    // SAFETY: `ctor` is the verified entry point resolved from the loaded grammar DLL.
    let language = unsafe { ctor() };
    if language.is_null() {
        // SAFETY: `module` was loaded above and must be released on null language.
        unsafe {
            let _ = FreeLibrary(module);
        }
        return Err(GrammarLoadError::NullLanguage);
    }
    // SAFETY: `language` is non-null and points to static grammar metadata inside `module`.
    let abi_version = unsafe { ts_language_abi_version(language) };
    if !(TREE_SITTER_MIN_COMPATIBLE_LANGUAGE_VERSION..=TREE_SITTER_LANGUAGE_VERSION)
        .contains(&abi_version)
    {
        // SAFETY: Reject incompatible ABI immediately and unload the DLL.
        unsafe {
            let _ = FreeLibrary(module);
        }
        return Err(GrammarLoadError::IncompatibleAbi {
            got: abi_version,
            min: TREE_SITTER_MIN_COMPATIBLE_LANGUAGE_VERSION,
            max: TREE_SITTER_LANGUAGE_VERSION,
        });
    }
    Ok(SharedLibrary {
        module,
        language,
        abi_version,
    })
}

#[cfg(not(windows))]
fn load_library_and_language(
    _dll_path: &Path,
    _lang_id: &str,
) -> Result<SharedLibrary, GrammarLoadError> {
    Err(GrammarLoadError::UnsupportedPlatform)
}

type CompiledQuery = (NonNull<TSQuery>, Vec<Option<u16>>);

fn compile_query(
    language: *const TSLanguage,
    source: &str,
) -> Result<CompiledQuery, (u32, u32)> {
    let len = u32::try_from(source.len()).map_err(|_| (0, u32::MAX))?;
    let (mut err_offset, mut err_type) = (0u32, 0u32);
    // SAFETY: `language` is valid and `source` has `len` readable UTF-8 bytes.
    let ptr = unsafe {
        ts_query_new(
            language,
            source.as_ptr().cast::<c_char>(),
            len,
            &mut err_offset,
            &mut err_type,
        )
    };
    let Some(query) = NonNull::new(ptr) else {
        return Err((err_offset, err_type));
    };
    // SAFETY: `query` is valid and returns the exact number of capture names in this query.
    let count = unsafe { ts_query_capture_count(query.as_ptr()) };
    let mut map = Vec::with_capacity(count as usize);
    for id in 0..count {
        let mut name_len = 0u32;
        // SAFETY: `id < count` satisfies `ts_query_capture_name_for_id` precondition.
        let name_ptr = unsafe { ts_query_capture_name_for_id(query.as_ptr(), id, &mut name_len) };
        if name_ptr.is_null() {
            map.push(None);
            continue;
        }
        // SAFETY: `name_ptr` is valid for `name_len` bytes while `query` lives.
        let slice = unsafe { std::slice::from_raw_parts(name_ptr.cast::<u8>(), name_len as usize) };
        let slot = std::str::from_utf8(slice).ok().and_then(capture_to_token_kind);
        map.push(slot);
    }
    Ok((query, map))
}
