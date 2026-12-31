// @author kongweiguang
#![deny(unsafe_code)]

//! DD-11 breadcrumb async sibling loader, symbol-segment jump handling, and Outline collapse/filter
//! actions wired through the existing `StatusbarMsg` route without touching `messages.rs`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use super::super::breadcrumbs::{BreadcrumbDropdownEntry, parse_breadcrumb_segments};
use super::super::types::{BreadcrumbSegment, SegmentKind};
use crate::workbench_app::emit::project::outline::symbol_kind_icon;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::model::OutlineRow;
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};

struct PendingBreadcrumbLoad {
    dir_gen: u64,
    rx: Receiver<Result<Vec<BreadcrumbDropdownEntry>, String>>,
}

thread_local! {
    static PENDING_BREADCRUMB_LOAD: RefCell<Option<PendingBreadcrumbLoad>> = const { RefCell::new(None) };
    static OUTLINE_ID_MAP: RefCell<BTreeMap<u64, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// Computes a stable 56-bit FNV-1a route hash for an Outline symbol path ID.
///
/// Masked to 56 bits to match `StatusbarMsg::OutlineToggleNode` encoding losslessly.
#[must_use]
pub(crate) fn outline_id_hash(symbol_path: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in symbol_path.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash & 0x00ff_ffff_ffff_ffff
}

/// Registers a stable Outline symbol path ID for click-time collapse toggling.
pub(crate) fn register_outline_id(symbol_path: &str) -> u64 {
    let hash = outline_id_hash(symbol_path);
    OUTLINE_ID_MAP.with(|map| {
        map.borrow_mut().insert(hash, symbol_path.to_owned());
    });
    hash
}

/// Drops stale Outline path IDs that are no longer present in the emitted Outline tree.
pub(crate) fn retain_outline_ids(active_hashes: &[u64]) {
    OUTLINE_ID_MAP.with(|map| {
        map.borrow_mut()
            .retain(|hash, _| active_hashes.contains(hash));
    });
}

/// Resolves the live symbol chain (`[Type, Fn]`) enclosing `cursor_line` from LSP or local AST.
#[must_use]
pub(crate) fn resolve_symbol_chain(
    lsp_symbols: &[kode_lsp::LspDocumentSymbol],
    local_outline: &[OutlineRow],
    cursor_line: u64,
) -> Vec<BreadcrumbSegment> {
    if !lsp_symbols.is_empty() {
        let mut chain = Vec::new();
        collect_enclosing_lsp_chain(lsp_symbols, cursor_line, &mut chain);
        if !chain.is_empty() {
            return chain
                .into_iter()
                .rev()
                .take(2)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
        }
    }
    // Fall back to the most recent local outline symbol starting at or before `cursor_line`.
    if let Some(sym) = local_outline
        .iter()
        .filter(|s| s.line <= cursor_line)
        .max_by_key(|s| s.line)
    {
        return vec![BreadcrumbSegment {
            label: sym.name.clone(),
            kind: SegmentKind::Symbol {
                line: sym.line,
                col: 1,
            },
            icon: symbol_kind_icon(sym.kind),
        }];
    }
    Vec::new()
}

fn collect_enclosing_lsp_chain(
    symbols: &[kode_lsp::LspDocumentSymbol],
    cursor_line: u64,
    out: &mut Vec<BreadcrumbSegment>,
) {
    let Some(best) = symbols
        .iter()
        .filter(|s| s.line <= cursor_line)
        .max_by_key(|s| (s.line, s.col))
    else {
        return;
    };
    out.push(BreadcrumbSegment {
        label: best.name.clone(),
        kind: SegmentKind::Symbol {
            line: best.line,
            col: best.col,
        },
        icon: symbol_kind_icon(&best.kind),
    });
    if !best.children.is_empty() {
        collect_enclosing_lsp_chain(&best.children, cursor_line, out);
    }
}

/// Lists directory sibling entries honoring `cancel`, sorting directories before files.
pub(crate) fn scan_dir_siblings(
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<BreadcrumbDropdownEntry>, String> {
    let reader = std::fs::read_dir(dir)
        .map_err(|err| format!("failed to list {}: {err}", dir.display()))?;
    let mut entries = Vec::new();
    for item in reader {
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled".to_owned());
        }
        let Ok(entry) = item else {
            continue;
        };
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
        let label = entry.file_name().to_string_lossy().into_owned();
        entries.push(BreadcrumbDropdownEntry {
            label,
            path,
            is_dir,
            line: None,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
    });
    Ok(entries)
}

/// Collects sibling symbols for a clicked symbol breadcrumb segment.
fn collect_sibling_symbols(
    lsp_symbols: &[kode_lsp::LspDocumentSymbol],
    local_outline: &[OutlineRow],
    active_path: PathBuf,
    target_line: u64,
) -> Vec<BreadcrumbDropdownEntry> {
    if !lsp_symbols.is_empty()
        && let Some(siblings) = find_sibling_slice(lsp_symbols, target_line)
    {
        return siblings
            .iter()
            .map(|sym| BreadcrumbDropdownEntry {
                label: format!("{} {}", sym.kind, sym.name),
                path: active_path.clone(),
                is_dir: false,
                line: Some(sym.line),
            })
            .collect();
    }
    local_outline
        .iter()
        .map(|sym| BreadcrumbDropdownEntry {
            label: format!("{} {}", sym.kind, sym.name),
            path: active_path.clone(),
            is_dir: false,
            line: Some(sym.line),
        })
        .collect()
}

fn find_sibling_slice(
    symbols: &[kode_lsp::LspDocumentSymbol],
    target_line: u64,
) -> Option<&[kode_lsp::LspDocumentSymbol]> {
    for sym in symbols {
        if sym.line == target_line {
            return Some(symbols);
        }
        if let Some(inner) = find_sibling_slice(&sym.children, target_line) {
            return Some(inner);
        }
    }
    None
}

/// Opens the anchored breadcrumb dropdown (or toggles it closed when re-clicking the active segment).
pub(super) fn open_breadcrumb_dropdown(state: &mut WorkbenchState, idx: usize) {
    state.shell.statusbar_picker.close();
    if state.shell.breadcrumb_dropdown.open
        && state.shell.breadcrumb_dropdown.focused_index == Some(idx)
    {
        state.shell.breadcrumb_dropdown.close();
        return;
    }
    let Ok(c) = state.controller.try_borrow() else {
        return;
    };
    let active_rel = c.active_relative_path();
    let cursor_line = c.active_nav_location().map_or(1, |(_, l, _)| l);
    let lsp_syms = &state.lsp_bridge.intel().document_symbols;
    let local_outline: Vec<OutlineRow> = c
        .active_outline_symbols()
        .into_iter()
        .map(|sym| OutlineRow {
            name: sym.name,
            kind: symbol_kind_static(sym.kind),
            line: sym.line,
        })
        .collect();
    let symbol_tail = resolve_symbol_chain(lsp_syms, &local_outline, cursor_line);
    let segments = parse_breadcrumb_segments(&active_rel, &symbol_tail);
    let Some(segment) = segments.get(idx) else {
        let dir = PathBuf::from(c.active_entry_base_dir());
        drop(c);
        start_dir_load(state, idx, dir, None);
        return;
    };
    match &segment.kind {
        SegmentKind::Dir(rel) => {
            let target_dir = c.workspace_root_path().join(rel);
            let preselect = segments
                .get(idx + 1)
                .filter(|next| matches!(next.kind, SegmentKind::Dir(_) | SegmentKind::File(_)))
                .map(|next| next.label.clone());
            drop(c);
            start_dir_load(state, idx, target_dir, preselect);
        }
        SegmentKind::File(rel) => {
            let full = c.workspace_root_path().join(rel);
            let target_dir = full.parent().map_or_else(
                || c.workspace_root_path().to_path_buf(),
                Path::to_path_buf,
            );
            let preselect = Some(segment.label.clone());
            drop(c);
            start_dir_load(state, idx, target_dir, preselect);
        }
        SegmentKind::Special => {
            drop(c);
            focus_editor_from_breadcrumb(state);
        }
        SegmentKind::Symbol { line, .. } => {
            let active_abs = c.workspace_root_path().join(&active_rel);
            let entries = collect_sibling_symbols(lsp_syms, &local_outline, active_abs, *line);
            let target_line = *line;
            drop(c);
            let (dir_gen, _cancel) = state.shell.breadcrumb_dropdown.begin_load(idx, active_rel.into());
            let _ = state.shell.breadcrumb_dropdown.apply_load_result(dir_gen, Ok(entries));
            if let Some(pos) = state.shell.breadcrumb_dropdown.entries.iter().position(|e| e.line == Some(target_line)) {
                state.shell.breadcrumb_dropdown.selected = pos;
            }
        }
    }
}

fn start_dir_load(state: &mut WorkbenchState, idx: usize, target_dir: PathBuf, preselect: Option<String>) {
    let (dir_gen, cancel) = state.shell.breadcrumb_dropdown.begin_load(idx, target_dir.clone());
    state.shell.breadcrumb_dropdown.set_preselect_label(preselect);
    // Capture the wake handle before spawning so async completion always schedules a UI poll.
    let wake = state.controller.try_borrow().ok().and_then(|c| c.wake_handle());
    let (tx, rx) = mpsc::channel();
    PENDING_BREADCRUMB_LOAD.with(|slot| *slot.borrow_mut() = Some(PendingBreadcrumbLoad { dir_gen, rx }));
    let cancel_bg = Arc::clone(&cancel);
    let spawned = std::thread::Builder::new()
        .name("kode-breadcrumb-dir".to_owned())
        .spawn(move || {
            let result = scan_dir_siblings(&target_dir, &cancel_bg);
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake.notify();
            }
        });
    if let Err(err) = spawned {
        PENDING_BREADCRUMB_LOAD.with(|slot| *slot.borrow_mut() = None);
        let _ = state.shell.breadcrumb_dropdown.apply_load_result(
            dir_gen,
            Err(format!("failed to scan directory: {err}")),
        );
        return;
    }
    // Opportunistically drain fast local filesystem listings without blocking the UI thread.
    let _ = poll_breadcrumb_loads(state);
}

/// Polls any completed async breadcrumb directory listing and applies it if `dir_gen` matches.
pub(crate) fn poll_breadcrumb_loads(state: &mut WorkbenchState) -> bool {
    let done = PENDING_BREADCRUMB_LOAD.with(|slot| {
        let mut guard = slot.borrow_mut();
        let pending = guard.as_ref()?;
        match pending.rx.try_recv() {
            Ok(result) => {
                let dir_gen = pending.dir_gen;
                *guard = None;
                Some((dir_gen, result))
            }
            Err(TryRecvError::Disconnected) => {
                let dir_gen = pending.dir_gen;
                *guard = None;
                Some((dir_gen, Err("breadcrumb directory worker stopped".to_owned())))
            }
            Err(TryRecvError::Empty) => None,
        }
    });
    let Some((dir_gen, result)) = done else {
        return false;
    };
    state
        .shell
        .breadcrumb_dropdown
        .apply_load_result(dir_gen, result)
}

/// Moves the selected index inside the open breadcrumb popup (`delta` = `-1` or `+1`).
pub(super) fn move_breadcrumb_selection(state: &mut WorkbenchState, delta: i8) {
    let len = state.shell.breadcrumb_dropdown.entries.len();
    if len == 0 {
        return;
    }
    let cur = state.shell.breadcrumb_dropdown.selected.min(len - 1);
    let next = if delta < 0 {
        cur.saturating_sub(1)
    } else {
        (cur + 1).min(len - 1)
    };
    state.shell.breadcrumb_dropdown.selected = next;
}

/// Accepts the breadcrumb dropdown entry at `index`, jumping to the file, dir, or symbol.
pub(super) fn accept_breadcrumb_entry(state: &mut WorkbenchState, index: usize) {
    let Some(entry) = state.shell.breadcrumb_dropdown.entries.get(index).cloned() else {
        return;
    };
    if entry.is_dir {
        let seg_idx = state.shell.breadcrumb_dropdown.focused_index.unwrap_or(0);
        start_dir_load(state, seg_idx, entry.path, None);
        return;
    }
    state.shell.breadcrumb_dropdown.close();
    let Ok(mut c) = state.controller.try_borrow_mut() else {
        return;
    };
    let rel = entry
        .path
        .strip_prefix(c.workspace_root_path())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| entry.path.to_string_lossy().replace('\\', "/"));
    if let Some(line) = entry.line {
        let _ = c.open_file_at(&rel, line, 1);
    } else {
        let _ = c.open_file(&rel);
    }
}

/// Toggles collapse state for one Outline node by its stable path-ID hash.
pub(super) fn toggle_outline_node(state: &mut WorkbenchState, hash: u64) {
    let id = OUTLINE_ID_MAP.with(|map| map.borrow().get(&hash).cloned());
    let Some(id) = id else {
        return;
    };
    let collapsed = &mut state.lsp_bridge.intel_mut().outline_collapsed;
    if !collapsed.remove(&id) {
        collapsed.insert(id);
    }
}

/// Expands every collapsed node in the active Outline panel.
pub(super) fn outline_expand_all(state: &mut WorkbenchState) {
    state.lsp_bridge.intel_mut().outline_collapsed.clear();
}

/// Collapses all parent nodes currently registered in the active Outline panel.
pub(super) fn outline_collapse_all(state: &mut WorkbenchState) {
    let all_ids: Vec<String> =
        OUTLINE_ID_MAP.with(|map| map.borrow().values().cloned().collect());
    let collapsed = &mut state.lsp_bridge.intel_mut().outline_collapsed;
    collapsed.extend(all_ids);
}

/// Opens the Project dock if collapsed and reveals/selects the clicked breadcrumb folder.
pub(super) fn reveal_breadcrumb_folder(state: &mut WorkbenchState, idx: usize) {
    state.shell.statusbar_picker.close();
    state.shell.breadcrumb_dropdown.close();
    let folder_rel = {
        let Ok(c) = state.controller.try_borrow() else {
            return;
        };
        let active_rel = c.active_relative_path();
        let segments = parse_breadcrumb_segments(&active_rel, &[]);
        match segments.get(idx).map(|s| &s.kind) {
            Some(SegmentKind::Dir(rel)) => kode_core::format_display_path(rel),
            _ => return,
        }
    };
    state.shell.w6.close_explorer_filter();
    state.shell.activate_panel(PanelId::Project);
    if let Ok(mut c) = state.controller.try_borrow_mut() {
        let _ = c.locate_path(&folder_rel);
    }
    state.shell.w6.pending_explorer_reveal = true;
    let _ = crate::workbench_app::input::reconcile_explorer_reveal(state);
}

/// Opens the Go to Symbol (`Ctrl+Shift+O`) picker populated with the active document's symbols.
pub(super) fn open_symbols_from_breadcrumb(state: &mut WorkbenchState) {
    state.shell.statusbar_picker.close();
    state.shell.breadcrumb_dropdown.close();
    crate::workbench_app::messages::search_quick_open::open_quick_open(
        state,
        QuickOpenMode::Symbols,
    );
}

/// Dismisses statusbar/breadcrumb popups and returns keyboard focus to the active editor.
pub(super) fn focus_editor_from_breadcrumb(state: &mut WorkbenchState) {
    state.shell.statusbar_picker.close();
    state.shell.breadcrumb_dropdown.close();
    state.shell.active_input = ActiveInput::Editor;
}

/// Dispatches DD-11 breadcrumb and Outline statusbar messages.
pub(super) fn reduce_dd11_statusbar(state: &mut WorkbenchState, msg: super::StatusbarMsg) {
    use super::StatusbarMsg;
    match msg {
        StatusbarMsg::BreadcrumbClick(idx) => open_breadcrumb_dropdown(state, idx),
        StatusbarMsg::BreadcrumbRevealFolder(idx) => reveal_breadcrumb_folder(state, idx),
        StatusbarMsg::BreadcrumbOpenSymbols => open_symbols_from_breadcrumb(state),
        StatusbarMsg::BreadcrumbFocusEditor => focus_editor_from_breadcrumb(state),
        StatusbarMsg::BreadcrumbAccept(idx) => accept_breadcrumb_entry(state, idx),
        StatusbarMsg::BreadcrumbMove(delta) => move_breadcrumb_selection(state, delta),
        StatusbarMsg::BreadcrumbClose => state.shell.breadcrumb_dropdown.close(),
        StatusbarMsg::OutlineToggleNode(hash) => toggle_outline_node(state, hash),
        StatusbarMsg::OutlineExpandAll => outline_expand_all(state),
        StatusbarMsg::OutlineCollapseAll => outline_collapse_all(state),
        StatusbarMsg::OutlineClearFilter => outline_clear_filter(state),
        StatusbarMsg::OutlineToggleSort => { state.shell.w6.outline_sort_alpha = !state.shell.w6.outline_sort_alpha; }
        _ => {}
    }
}

/// Clears the active Outline filter query.
pub(super) fn outline_clear_filter(state: &mut WorkbenchState) {
    state.lsp_bridge.intel_mut().outline_filter.clear();
}

const fn symbol_kind_static(kind: crate::workbench_app::quick_open::SymbolKind) -> &'static str {
    use crate::workbench_app::quick_open::SymbolKind;
    match kind {
        SymbolKind::Function => "fn",
        SymbolKind::Struct => "struct",
        SymbolKind::Enum => "enum",
        SymbolKind::Trait => "trait",
        SymbolKind::Impl => "impl",
        SymbolKind::Module => "mod",
        SymbolKind::Const => "const",
        SymbolKind::Type => "type",
        SymbolKind::Class => "class",
        SymbolKind::Interface => "iface",
        SymbolKind::Method => "method",
        SymbolKind::Heading => "heading",
    }
}

#[cfg(test)]
#[path = "breadcrumbs_outline_tests.rs"]
mod tests;
