// @author kongweiguang
#![allow(
    unsafe_code,
    reason = "Confined single-file FFI boundary for vendored tree-sitter C runtime and Win32 LoadLibraryW grammar packs"
)]

//! Confined FFI bridge to vendored MIT `tree-sitter 0.26.11` and lazy Win32 `grammars/<lang>.dll`
//! loader with predicate evaluation, capture precedence flattening, and injection queries.

use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;

use super::query_map::{capture_specificity, capture_to_token_kind};
use super::ts_predicates::{
    InjectionRegion, PatternPredicate, PredicateToken, ScoredCapture, decode_predicate_group,
    flatten_scored_captures, injection_language_property, predicates_match,
};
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

#[repr(C)] #[derive(Clone, Copy)]
struct TSNode { context: [u32; 4], id: *const c_void, tree: *const TSTree }
#[repr(C)] #[derive(Clone, Copy)]
struct TSQueryCapture { node: TSNode, index: u32 }
#[repr(C)] #[derive(Clone, Copy)]
struct TSQueryMatch { id: u32, pattern_index: u16, capture_count: u16, captures: *const TSQueryCapture }
#[repr(C)] #[derive(Clone, Copy)]
struct TSQueryPredicateStep { step_type: u32, value_id: u32 }

const PRED_STEP_DONE: u32 = 0;
const PRED_STEP_CAPTURE: u32 = 1;
const PRED_STEP_STRING: u32 = 2;

unsafe extern "C" {
    fn ts_parser_new() -> *mut TSParser;
    fn ts_parser_delete(parser: *mut TSParser);
    fn ts_parser_set_language(parser: *mut TSParser, language: *const TSLanguage) -> bool;
    fn ts_parser_parse_string(parser: *mut TSParser, old_tree: *const TSTree, string: *const c_char, length: u32) -> *mut TSTree;
    fn ts_tree_delete(tree: *mut TSTree);
    fn ts_tree_edit(tree: *mut TSTree, edit: *const TsInputEdit);
    fn ts_tree_root_node(tree: *const TSTree) -> TSNode;
    fn ts_node_start_byte(node: TSNode) -> u32;
    fn ts_node_end_byte(node: TSNode) -> u32;
    fn ts_language_abi_version(language: *const TSLanguage) -> u32;
    fn ts_query_new(language: *const TSLanguage, source: *const c_char, source_len: u32, error_offset: *mut u32, error_type: *mut u32) -> *mut TSQuery;
    fn ts_query_delete(query: *mut TSQuery);
    fn ts_query_pattern_count(query: *const TSQuery) -> u32;
    fn ts_query_capture_count(query: *const TSQuery) -> u32;
    fn ts_query_capture_name_for_id(query: *const TSQuery, index: u32, length: *mut u32) -> *const c_char;
    fn ts_query_string_count(query: *const TSQuery) -> u32;
    fn ts_query_string_value_for_id(query: *const TSQuery, index: u32, length: *mut u32) -> *const c_char;
    fn ts_query_predicates_for_pattern(query: *const TSQuery, pattern_index: u32, step_count: *mut u32) -> *const TSQueryPredicateStep;
    fn ts_query_cursor_new() -> *mut TSQueryCursor;
    fn ts_query_cursor_delete(cursor: *mut TSQueryCursor);
    fn ts_query_cursor_set_match_limit(cursor: *mut TSQueryCursor, limit: u32);
    fn ts_query_cursor_set_byte_range(cursor: *mut TSQueryCursor, start_byte: u32, end_byte: u32) -> bool;
    fn ts_query_cursor_exec(cursor: *mut TSQueryCursor, query: *const TSQuery, node: TSNode);
    fn ts_query_cursor_next_match(cursor: *mut TSQueryCursor, match_out: *mut TSQueryMatch) -> bool;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
    fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
    fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
}

struct SharedLibrary {
    #[cfg(windows)]
    module: *mut c_void,
    language: *const TSLanguage,
    abi_version: u32,
}

// SAFETY: Loaded grammar tables are immutable static read-only data freed on final `Arc` drop.
unsafe impl Send for SharedLibrary {}
// SAFETY: Immutable language tables can be shared concurrently across parser instances.
unsafe impl Sync for SharedLibrary {}

impl Drop for SharedLibrary {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.module.is_null() {
            // SAFETY: `self.module` came from `LoadLibraryW` and drops after all `Arc` owners.
            unsafe { let _ = FreeLibrary(self.module); }
        }
    }
}

#[derive(Clone)]
struct CaptureMeta {
    name: String,
    token_kind: Option<u16>,
    specificity: u8,
}

struct CompiledQueryObj {
    ptr: NonNull<TSQuery>,
    captures: Vec<CaptureMeta>,
    predicates: Vec<Vec<PatternPredicate>>,
}

// SAFETY: `TSQuery` is immutable after `ts_query_new` and deleted before `SharedLibrary`.
unsafe impl Send for CompiledQueryObj {}
// SAFETY: `ts_query_cursor_exec` reads `TSQuery` without mutating it.
unsafe impl Sync for CompiledQueryObj {}

impl Drop for CompiledQueryObj {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` came from `ts_query_new` and is deleted once on owner drop.
        unsafe { ts_query_delete(self.ptr.as_ptr()); }
    }
}

/// Loaded, ABI-validated external grammar paired with compiled highlight/injection queries.
pub struct LoadedGrammar {
    library: Arc<SharedLibrary>,
    highlights: Option<CompiledQueryObj>,
    injections: Option<CompiledQueryObj>,
    query_error: Option<(u32, u32)>,
    injection_error: Option<(u32, u32)>,
}

impl std::fmt::Debug for LoadedGrammar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedGrammar")
            .field("abi", &self.library.abi_version)
            .field("hi", &self.highlights.is_some())
            .field("inj", &self.injections.is_some())
            .field("hi_err", &self.query_error)
            .field("inj_err", &self.injection_error)
            .finish()
    }
}

impl LoadedGrammar {
    /// Loads `<grammars_dir>/<lang_id>.dll` with an optional `highlights.scm` query.
    pub fn load(
        grammars_dir: &Path,
        lang_id: &str,
        scm_source: Option<&str>,
    ) -> Result<Self, GrammarLoadError> {
        Self::load_bundle(grammars_dir, lang_id, scm_source, None)
    }

    /// Loads `<grammars_dir>/<lang_id>.dll` with optional `highlights.scm` and `injections.scm`.
    pub fn load_bundle(
        grammars_dir: &Path,
        lang_id: &str,
        highlights_scm: Option<&str>,
        injections_scm: Option<&str>,
    ) -> Result<Self, GrammarLoadError> {
        let dll_path = confine_grammar_dll_path(grammars_dir, lang_id)?;
        let library = Arc::new(load_library_and_language(&dll_path, lang_id)?);
        let (highlights, query_error) = compile_optional(library.language, highlights_scm);
        let (injections, injection_error) = compile_optional(library.language, injections_scm);
        Ok(Self { library, highlights, injections, query_error, injection_error })
    }

    /// Returns whether `highlights.scm` compiled cleanly against this grammar.
    #[must_use] pub const fn has_query(&self) -> bool { self.highlights.is_some() }
    /// Returns whether `injections.scm` compiled cleanly against this grammar.
    #[must_use] pub const fn has_injections(&self) -> bool { self.injections.is_some() }
    /// Returns `(byte_offset, ts_query_error_code)` when `highlights.scm` failed to compile.
    #[must_use] pub const fn query_error(&self) -> Option<(u32, u32)> { self.query_error }
    /// Returns `(byte_offset, ts_query_error_code)` when `injections.scm` failed to compile.
    #[must_use] pub const fn injection_error(&self) -> Option<(u32, u32)> { self.injection_error }
    /// Returns the validated ABI version reported by `ts_language_abi_version`.
    #[must_use] pub fn abi_version(&self) -> u32 { self.library.abi_version }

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
        Some(TsDocument { _library: Arc::clone(&self.library), parser, tree: None })
    }

    /// Queries flattened, predicate-filtered highlight spans intersecting `[range_start..range_end)`.
    #[must_use]
    pub fn query_spans(
        &self,
        doc: &TsDocument,
        source: &str,
        range_start: usize,
        range_end: usize,
    ) -> Vec<HighlightSpan> {
        let (Some(query), Some(tree)) = (self.highlights.as_ref(), doc.tree) else {
            return Vec::new();
        };
        let mut raw = Vec::new();
        run_query_matches(query, tree, source, range_start, range_end, |pat_idx, caps, ranges| {
            if let Some(preds) = query.predicates.get(pat_idx as usize)
                && !predicates_match(preds, source, ranges)
            {
                return;
            }
            for cap in caps {
                let Some(meta) = query.captures.get(cap.index as usize) else { continue };
                let Some(token_kind) = meta.token_kind else { continue };
                // SAFETY: `cap.node` belongs to `tree`, which stays alive for this call.
                let (s, e) = unsafe { (ts_node_start_byte(cap.node), ts_node_end_byte(cap.node)) };
                if e > s {
                    raw.push(ScoredCapture {
                        start_byte: s,
                        end_byte: e,
                        pattern_index: pat_idx,
                        specificity: meta.specificity,
                        token_kind,
                    });
                }
            }
        });
        flatten_scored_captures(&raw)
    }

    /// Extracts embedded language injection ranges (e.g. Markdown fenced code, HTML scripts).
    #[must_use]
    pub fn query_injections(
        &self,
        doc: &TsDocument,
        source: &str,
        range_start: usize,
        range_end: usize,
    ) -> Vec<InjectionRegion> {
        let (Some(query), Some(tree)) = (self.injections.as_ref(), doc.tree) else {
            return Vec::new();
        };
        let mut regions = Vec::new();
        run_query_matches(query, tree, source, range_start, range_end, |pat_idx, caps, ranges| {
            let preds = query.predicates.get(pat_idx as usize).map_or(&[][..], Vec::as_slice);
            if !predicates_match(preds, source, ranges) {
                return;
            }
            let mut lang = injection_language_property(preds).map(str::to_owned);
            let mut content = None;
            for cap in caps {
                let Some(meta) = query.captures.get(cap.index as usize) else { continue };
                // SAFETY: `cap.node` belongs to `tree`, which stays alive for this call.
                let (s, e) = unsafe { (ts_node_start_byte(cap.node) as usize, ts_node_end_byte(cap.node) as usize) };
                if e <= s { continue; }
                if meta.name == "injection.language"
                    && let Some(slice) = source.get(s..e)
                {
                    lang = Some(slice.trim().to_owned());
                } else if meta.name == "injection.content" {
                    content = Some((s, e));
                }
            }
            if let (Some(language), Some((start_byte, end_byte))) = (lang, content) {
                regions.push(InjectionRegion { language, start_byte, end_byte });
            }
        });
        regions
    }
}

fn run_query_matches(
    query: &CompiledQueryObj,
    tree: NonNull<TSTree>,
    source: &str,
    range_start: usize,
    range_end: usize,
    mut on_match: impl FnMut(u16, &[TSQueryCapture], &[(u32, usize, usize)]),
) {
    let end = range_end.min(source.len()).min(range_start.saturating_add(MAX_QUERY_RANGE_BYTES));
    if end <= range_start {
        return;
    }
    let (Ok(start_u32), Ok(end_u32)) = (u32::try_from(range_start), u32::try_from(end)) else {
        return;
    };
    // SAFETY: `ts_query_cursor_new` allocates a cursor deleted before return.
    let Some(cursor) = NonNull::new(unsafe { ts_query_cursor_new() }) else {
        return;
    };
    let mut ranges = Vec::with_capacity(8);
    // SAFETY: `cursor`, `query.ptr`, and `tree` are valid non-null handles for this call.
    unsafe {
        ts_query_cursor_set_match_limit(cursor.as_ptr(), 1024);
        let _ = ts_query_cursor_set_byte_range(cursor.as_ptr(), start_u32, end_u32);
        let root = ts_tree_root_node(tree.as_ptr());
        ts_query_cursor_exec(cursor.as_ptr(), query.ptr.as_ptr(), root);
        let mut matched = TSQueryMatch {
            id: 0,
            pattern_index: 0,
            capture_count: 0,
            captures: std::ptr::null(),
        };
        while ts_query_cursor_next_match(cursor.as_ptr(), &mut matched) {
            if matched.captures.is_null() || matched.capture_count == 0 {
                continue;
            }
            let caps = std::slice::from_raw_parts(matched.captures, usize::from(matched.capture_count));
            ranges.clear();
            for cap in caps {
                ranges.push((cap.index, ts_node_start_byte(cap.node) as usize, ts_node_end_byte(cap.node) as usize));
            }
            on_match(matched.pattern_index, caps, &ranges);
        }
        ts_query_cursor_delete(cursor.as_ptr());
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
        f.debug_struct("TsDocument").field("has_tree", &self.tree.is_some()).finish()
    }
}

// SAFETY: `TsDocument` exclusively owns its `TSParser` and `TSTree`.
unsafe impl Send for TsDocument {}

impl Drop for TsDocument {
    fn drop(&mut self) {
        if let Some(tree) = self.tree.take() {
            // SAFETY: `tree` is exclusively owned by `self` and deleted before `parser`.
            unsafe { ts_tree_delete(tree.as_ptr()); }
        }
        // SAFETY: `self.parser` is exclusively owned by `self` and deleted before `_library`.
        unsafe { ts_parser_delete(self.parser.as_ptr()); }
    }
}

impl TsDocument {
    /// Parses (or incrementally re-parses when a prior edited tree exists) UTF-8 `source`.
    pub fn parse(&mut self, source: &str) -> bool {
        let Ok(len) = u32::try_from(source.len()) else { return false };
        let old_ptr = self.tree.map_or(std::ptr::null(), |t| t.as_ptr().cast_const());
        // SAFETY: `self.parser` is valid, `old_ptr` is null or owned, and `source` covers `len` bytes.
        let new_ptr = unsafe { ts_parser_parse_string(self.parser.as_ptr(), old_ptr, source.as_ptr().cast::<c_char>(), len) };
        let Some(new_tree) = NonNull::new(new_ptr) else { return false };
        if let Some(prev) = self.tree.replace(new_tree) {
            // SAFETY: `prev` was replaced and has no other reference.
            unsafe { ts_tree_delete(prev.as_ptr()); }
        }
        true
    }

    /// Applies an incremental edit to the retained syntax tree prior to the next `parse`.
    pub fn edit(&mut self, edit: TsInputEdit) {
        if let Some(tree) = self.tree {
            // SAFETY: `tree` is exclusively owned and `edit` is a valid `TsInputEdit` struct.
            unsafe { ts_tree_edit(tree.as_ptr(), &edit); }
        }
    }
    /// Reports whether the document currently holds a parsed syntax tree.
    #[must_use] pub const fn has_tree(&self) -> bool { self.tree.is_some() }
}

#[cfg(windows)]
fn load_library_and_language(dll_path: &Path, lang_id: &str) -> Result<SharedLibrary, GrammarLoadError> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dll_path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 path already confined to `grammars_dir`.
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    if module.is_null() { return Err(GrammarLoadError::LoadFailed(format!("LoadLibraryW failed for {}", dll_path.display()))); }
    let symbol = CString::new(format!("tree_sitter_{lang_id}")).map_err(|err| GrammarLoadError::LoadFailed(err.to_string()))?;
    // SAFETY: `module` is valid and `symbol` is a NUL-terminated ASCII identifier.
    let proc = unsafe { GetProcAddress(module, symbol.as_ptr()) };
    if proc.is_null() {
        // SAFETY: `module` was loaded above and must be released on lookup failure.
        unsafe { let _ = FreeLibrary(module); }
        return Err(GrammarLoadError::LoadFailed(format!("missing exported symbol tree_sitter_{lang_id}")));
    }
    // SAFETY: Tree-sitter grammar DLLs export `const TSLanguage *tree_sitter_<lang>(void)`.
    let ctor: unsafe extern "C" fn() -> *const TSLanguage = unsafe { std::mem::transmute(proc) };
    // SAFETY: `ctor` is the verified entry point resolved from the loaded grammar DLL.
    let language = unsafe { ctor() };
    if language.is_null() {
        // SAFETY: `module` was loaded above and must be released on null language.
        unsafe { let _ = FreeLibrary(module); }
        return Err(GrammarLoadError::NullLanguage);
    }
    // SAFETY: `language` is non-null and points to static grammar metadata inside `module`.
    let abi_version = unsafe { ts_language_abi_version(language) };
    if !(TREE_SITTER_MIN_COMPATIBLE_LANGUAGE_VERSION..=TREE_SITTER_LANGUAGE_VERSION).contains(&abi_version) {
        // SAFETY: Reject incompatible ABI immediately and unload the DLL.
        unsafe { let _ = FreeLibrary(module); }
        return Err(GrammarLoadError::IncompatibleAbi { got: abi_version, min: TREE_SITTER_MIN_COMPATIBLE_LANGUAGE_VERSION, max: TREE_SITTER_LANGUAGE_VERSION });
    }
    Ok(SharedLibrary { module, language, abi_version })
}

#[cfg(not(windows))]
fn load_library_and_language(_dll_path: &Path, _lang_id: &str) -> Result<SharedLibrary, GrammarLoadError> {
    Err(GrammarLoadError::UnsupportedPlatform)
}

fn compile_optional(
    language: *const TSLanguage,
    src: Option<&str>,
) -> (Option<CompiledQueryObj>, Option<(u32, u32)>) {
    match src {
        Some(s) => match compile_query(language, s) {
            Ok(q) => (Some(q), None),
            Err(err) => (None, Some(err)),
        },
        None => (None, None),
    }
}

fn compile_query(language: *const TSLanguage, source: &str) -> Result<CompiledQueryObj, (u32, u32)> {
    let len = u32::try_from(source.len()).map_err(|_| (0, u32::MAX))?;
    let (mut err_offset, mut err_type) = (0u32, 0u32);
    // SAFETY: `language` is valid and `source` has `len` readable UTF-8 bytes.
    let ptr = unsafe { ts_query_new(language, source.as_ptr().cast::<c_char>(), len, &mut err_offset, &mut err_type) };
    let Some(query) = NonNull::new(ptr) else { return Err((err_offset, err_type)) };
    // SAFETY: `query` is valid and returns exact capture, string, and pattern counts.
    let (cap_count, str_count, pat_count) = unsafe { (ts_query_capture_count(query.as_ptr()), ts_query_string_count(query.as_ptr()), ts_query_pattern_count(query.as_ptr())) };
    let mut captures = Vec::with_capacity(cap_count as usize);
    for id in 0..cap_count {
        let name = read_query_string(query.as_ptr(), id, ts_query_capture_name_for_id);
        let token_kind = capture_to_token_kind(&name);
        let specificity = capture_specificity(&name);
        captures.push(CaptureMeta { name, token_kind, specificity });
    }
    let mut strings = Vec::with_capacity(str_count as usize);
    for id in 0..str_count {
        strings.push(read_query_string(query.as_ptr(), id, ts_query_string_value_for_id));
    }
    let mut predicates = Vec::with_capacity(pat_count as usize);
    for pat in 0..pat_count {
        let mut step_count = 0u32;
        // SAFETY: `pat < pat_count` satisfies `ts_query_predicates_for_pattern` precondition.
        let steps_ptr = unsafe { ts_query_predicates_for_pattern(query.as_ptr(), pat, &mut step_count) };
        let mut list = Vec::new();
        if !steps_ptr.is_null() && step_count > 0 {
            // SAFETY: `steps_ptr` covers `step_count` contiguous `TSQueryPredicateStep` entries.
            let steps = unsafe { std::slice::from_raw_parts(steps_ptr, step_count as usize) };
            let mut group = Vec::new();
            for step in steps {
                match step.step_type {
                    PRED_STEP_DONE => {
                        if let Some(pred) = decode_predicate_group(&group) { list.push(pred); }
                        group.clear();
                    }
                    PRED_STEP_CAPTURE => group.push(PredicateToken::Capture(step.value_id)),
                    PRED_STEP_STRING => {
                        if let Some(s) = strings.get(step.value_id as usize) {
                            group.push(PredicateToken::Str(s.clone()));
                        }
                    }
                    _ => {}
                }
            }
        }
        predicates.push(list);
    }
    Ok(CompiledQueryObj { ptr: query, captures, predicates })
}

fn read_query_string(
    query: *const TSQuery,
    id: u32,
    getter: unsafe extern "C" fn(*const TSQuery, u32, *mut u32) -> *const c_char,
) -> String {
    let mut len = 0u32;
    // SAFETY: Caller bounds `id` against the matching `ts_query_*_count` query size.
    let ptr = unsafe { getter(query, id, &mut len) };
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: `ptr` stays valid for `len` bytes for the lifetime of `query`.
    let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize) };
    std::str::from_utf8(slice).unwrap_or("").to_owned()
}
