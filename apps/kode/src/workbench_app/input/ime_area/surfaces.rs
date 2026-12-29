// @author kongweiguang
#![deny(unsafe_code)]

//! Full-surface IME caret/anchor resolution covering Editor (including soft-wrapped segments),
//! `QuickOpen`, Settings search, Explorer filter/rename/new-entry, Search inputs, Git filters,
//! Branch popups, Find/Replace, Commit composer, and Terminal.

use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Px, Rect};

use super::super::filter::editor_owns_input;
use crate::workbench_app::font_metrics::TextMetrics;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::ActiveInput;

const EDITOR_LINES_KEY: NodeKey = NodeKey::from_str("kode/editor/surface").child(10);
const EDITOR_ROW_KEY_BASE: u64 = 1_000;
const MAX_WRAP_SEGMENTS_PER_LINE: u16 = 32;

pub(super) const SEARCH_ROOT_KEY: NodeKey = NodeKey::from_str("kode/search");
pub(super) const SEARCH_INPUT_KEY: NodeKey = SEARCH_ROOT_KEY.child(2);
pub(super) const SEARCH_TEXT_KEY: NodeKey = SEARCH_ROOT_KEY.child(4);
pub(super) const SEARCH_INCLUDE_KEY: NodeKey = SEARCH_ROOT_KEY.child(30);
pub(super) const SEARCH_EXCLUDE_KEY: NodeKey = SEARCH_ROOT_KEY.child(35);
pub(super) const SEARCH_REPLACE_KEY: NodeKey = SEARCH_ROOT_KEY.child(40);
pub(super) const COMMIT_INPUT_KEY: NodeKey = NodeKey::from_str("kode/commit").child(20).child(10);
pub(super) const COMMIT_TEXT_KEY: NodeKey = NodeKey::from_str("kode/commit").child(20).child(11);
pub(super) const TERMINAL_GRID_KEY: NodeKey = NodeKey::from_str("kode/terminal/root").child(2);
pub(super) const TERMINAL_ROW_KEY_BASE: u64 = 100;
pub(super) const FIND_CARD_KEY: NodeKey = NodeKey::from_str("kode/editor/find-card");
pub(super) const FIND_QUERY_BOX_KEY: NodeKey = FIND_CARD_KEY.child(1);
pub(super) const FIND_QUERY_TEXT_KEY: NodeKey = FIND_CARD_KEY.child(1).child(1);
pub(super) const FIND_REPLACE_KEY: NodeKey = FIND_CARD_KEY.child(31).child(1);
pub(super) const QUICK_OPEN_INPUT_KEY: NodeKey = NodeKey::from_str("kode/quick_open/card").child(2);
pub(super) const QUICK_OPEN_TEXT_KEY: NodeKey = QUICK_OPEN_INPUT_KEY.child(3);
pub(super) const SETTINGS_SEARCH_BOX_KEY: NodeKey = NodeKey::from_str("kode/settings/card")
    .child(2)
    .child(1)
    .child(100);
pub(super) const SETTINGS_SEARCH_TEXT_KEY: NodeKey = SETTINGS_SEARCH_BOX_KEY.child(2);
pub(super) const EXPLORER_FILTER_BOX_KEY: NodeKey = NodeKey::from_str("kode/project").child(20);
pub(super) const EXPLORER_FILTER_TEXT_KEY: NodeKey = EXPLORER_FILTER_BOX_KEY.child(1);
pub(super) const EXPLORER_RENAME_BOX_KEY: NodeKey =
    NodeKey::from_str("kode/explorer_rename/card").child(2);
pub(super) const EXPLORER_RENAME_TEXT_KEY: NodeKey = EXPLORER_RENAME_BOX_KEY.child(3);
pub(super) const NEW_ENTRY_BOX_KEY: NodeKey = NodeKey::from_str("kode/prompt/dialog").child(3);
pub(super) const NEW_ENTRY_TEXT_KEY: NodeKey = NEW_ENTRY_BOX_KEY.child(4);
pub(super) const GIT_LOG_FILTER_BOX_KEY: NodeKey = NodeKey::from_str("kode/git_log/root")
    .child(5)
    .child(1)
    .child(2);
pub(super) const GIT_LOG_FILTER_TEXT_KEY: NodeKey = GIT_LOG_FILTER_BOX_KEY.child(2);
pub(super) const GIT_REFS_FILTER_BOX_KEY: NodeKey = NodeKey::from_str("kode/git_log/root")
    .child(3)
    .child(1)
    .child(1);
pub(super) const GIT_REFS_FILTER_TEXT_KEY: NodeKey = GIT_REFS_FILTER_BOX_KEY.child(2);
pub(super) const BRANCH_FILTER_BOX_KEY: NodeKey = NodeKey::from_str("kode/popup/menu")
    .child(1)
    .child(1);
pub(super) const BRANCH_FILTER_TEXT_KEY: NodeKey = NodeKey::from_str("kode/popup/menu")
    .child(1)
    .child(3);
pub(super) const NEW_BRANCH_BOX_KEY: NodeKey = NodeKey::from_str("kode/popup/menu")
    .child(20)
    .child(2)
    .child(1);
pub(super) const NEW_BRANCH_TEXT_KEY: NodeKey = NodeKey::from_str("kode/popup/menu")
    .child(20)
    .child(2)
    .child(2);

/// Resolves the live caret/anchor rectangle across every interactive text surface.
pub(super) fn resolve_active_ime_area(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
) -> Option<Rect<Px>> {
    let preedit_len = active_preedit_len(state);
    if let Some(rect) = resolve_modal_ime_area(state, ctx, preedit_len) {
        return Some(rect);
    }
    match state.shell.active_input {
        ActiveInput::Editor if editor_owns_input(state) => editor_caret_area(state, ctx),
        ActiveInput::Search => field_caret_rect(
            ctx,
            SEARCH_TEXT_KEY,
            SEARCH_INPUT_KEY,
            state.shell.search_query.len().saturating_add(preedit_len),
        ),
        ActiveInput::SearchInclude => ctx.node_bounds(LocalNodeKey::semantic(SEARCH_INCLUDE_KEY)),
        ActiveInput::SearchExclude => ctx.node_bounds(LocalNodeKey::semantic(SEARCH_EXCLUDE_KEY)),
        ActiveInput::SearchReplace => ctx.node_bounds(LocalNodeKey::semantic(SEARCH_REPLACE_KEY)),
        ActiveInput::Commit => field_caret_rect(
            ctx,
            COMMIT_TEXT_KEY,
            COMMIT_INPUT_KEY,
            state.shell.commit_composer.text().len().saturating_add(preedit_len),
        ),
        ActiveInput::GitLogFilter => field_caret_rect(
            ctx,
            GIT_LOG_FILTER_TEXT_KEY,
            GIT_LOG_FILTER_BOX_KEY,
            state.shell.w6.git_log_query.len().saturating_add(preedit_len),
        ),
        ActiveInput::BranchFilter => field_caret_rect(
            ctx,
            BRANCH_FILTER_TEXT_KEY,
            BRANCH_FILTER_BOX_KEY,
            state.shell.branch_filter.len().saturating_add(preedit_len),
        ),
        ActiveInput::NewBranch => field_caret_rect(
            ctx,
            NEW_BRANCH_TEXT_KEY,
            NEW_BRANCH_BOX_KEY,
            state.shell.new_branch_name.len().saturating_add(preedit_len),
        ),
        ActiveInput::Terminal => terminal_caret_area(state, ctx),
        ActiveInput::EditorFind => editor_find_caret_area(state, ctx),
        _ => None,
    }
}

/// Resolves IME anchor rectangles for modal dialogs and focused panel filter inputs.
fn resolve_modal_ime_area(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    preedit_len: usize,
) -> Option<Rect<Px>> {
    if let Some(prompt) = state.shell.new_entry_prompt.as_ref() {
        return field_caret_rect(
            ctx,
            NEW_ENTRY_TEXT_KEY,
            NEW_ENTRY_BOX_KEY,
            prompt.input.len().saturating_add(preedit_len),
        );
    }
    if let Some((_, draft)) = state.shell.w6.explorer_rename_prompt.as_ref() {
        return field_caret_rect(
            ctx,
            EXPLORER_RENAME_TEXT_KEY,
            EXPLORER_RENAME_BOX_KEY,
            draft.len().saturating_add(preedit_len),
        );
    }
    if state.shell.w6.floating_picker.open {
        let inner = crate::workbench_app::quick_open::QuickOpenMode::strip_prefix(
            &state.shell.w6.floating_picker.query,
        );
        return field_caret_rect(
            ctx,
            QUICK_OPEN_TEXT_KEY,
            QUICK_OPEN_INPUT_KEY,
            inner.len().saturating_add(preedit_len),
        );
    }
    if state.shell.settings_open && state.shell.settings.search_focused {
        return field_caret_rect(
            ctx,
            SETTINGS_SEARCH_TEXT_KEY,
            SETTINGS_SEARCH_BOX_KEY,
            state.shell.settings.search_query.len().saturating_add(preedit_len),
        );
    }
    if state.shell.w6.explorer_filter_focused && state.shell.w6.explorer_filter_open {
        return field_caret_rect(
            ctx,
            EXPLORER_FILTER_TEXT_KEY,
            EXPLORER_FILTER_BOX_KEY,
            state.shell.w6.explorer_filter_query.len().saturating_add(preedit_len),
        );
    }
    if state.shell.w6.git_log_refs_filter_focused {
        return field_caret_rect(
            ctx,
            GIT_REFS_FILTER_TEXT_KEY,
            GIT_REFS_FILTER_BOX_KEY,
            state.shell.w6.git_log_refs_filter.len().saturating_add(preedit_len),
        );
    }
    None
}

/// Computes the exact active preedit cursor byte offset when IME composition is active.
pub(super) fn active_preedit_len(state: &WorkbenchState) -> usize {
    state
        .ime_composition
        .as_ref()
        .filter(|_| state.ime_composing)
        .map_or(0, |comp| comp.caret_range_utf8.end.min(comp.text.len()))
}

/// Resolves a text node's caret rect with fallback to its owning input box bounds.
fn field_caret_rect(
    ctx: &EventCtx<'_>,
    text_key: NodeKey,
    box_key: NodeKey,
    byte_offset: usize,
) -> Option<Rect<Px>> {
    ctx.text_caret_rect(LocalNodeKey::semantic(text_key), byte_offset)
        .filter(|r| r.size.height.0 > 0.0)
        .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(box_key)))
}

/// Resolves the live Editor caret rectangle including soft-wrapped segments (`seg_idx > 0`).
pub(super) fn editor_caret_area(state: &WorkbenchState, ctx: &EventCtx<'_>) -> Option<Rect<Px>> {
    let wrap_cols = state.shell.settings.word_wrap.then(|| {
        crate::workbench_app::emit::editor_columns_for(
            state.shell.viewport_width,
            crate::workbench_app::shell_state::SideDockVisibility {
                left: state.shell.left.open,
                right: state.shell.right.open,
            },
        )
    });
    let tab_width = usize::from(state.shell.settings.tab_size.max(1));
    let split_active_pane = state.controller.try_borrow().ok().and_then(|c| {
        if !c.split_layout().split_active { return None; }
        let (line_no, slice_byte) = c.active_cursor_line_and_slice_byte()?;
        Some((c.split_layout().active_group.raw() as u32, line_no, slice_byte))
    });
    if let Some((pane_id, line_no, slice_byte)) = split_active_pane
        && let Some(rect) = super::super::editor::pointer::pane_hit::resolve_pane_ime_cursor_area(
            ctx, pane_id, line_no, slice_byte,
        )
    {
        return Some(rect);
    }
    let (line_number, seg_idx, cursor_in_seg) = state.controller.try_borrow().ok().and_then(|c| {
        let (line_no, slice_byte) = c.active_cursor_line_and_slice_byte()?;
        if let Some(cols) = wrap_cols {
            let line_text = c.line_text_for_view(line_no).unwrap_or_default();
            let breaks = kode_editor::view::word_wrap::compute_word_wrap_breaks(
                &line_text,
                cols.max(1),
                tab_width,
            );
            let (seg, seg_rel) =
                kode_editor::view::word_wrap::doc_byte_to_visual(&line_text, &breaks, slice_byte);
            Some((line_no, seg.min(u16::MAX as usize) as u16, seg_rel))
        } else {
            Some((line_no, 0, slice_byte))
        }
    })?;
    if seg_idx == 0 && !state.lsp_bridge.intel().inlay_hints.is_empty()
        && let Some(rect) = inlay_aware_caret_rect(state, ctx, line_number, cursor_in_seg)
    {
        return Some(rect);
    }
    compute_ime_cursor_area_for_segment(ctx, line_number, seg_idx, cursor_in_seg)
}

/// Resolves the exact caret rectangle on a row split by inline LSP inlay hint pills.
fn inlay_aware_caret_rect(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    line_number: u64,
    cursor_in_slice: usize,
) -> Option<Rect<Px>> {
    use crate::workbench_app::emit::editor::inlay_hints::{
        MAX_INLINE_INLAY_HINTS, inlay_seg_node_key, segment_for_source_byte,
        split_slice_with_inlay_hints,
    };
    let hints = state.lsp_bridge.intel().inlay_hints_for_line(line_number);
    if hints.is_empty() {
        return None;
    }
    let controller = state.controller.try_borrow().ok()?;
    let full_text = controller.line_text_for_view(line_number)?;
    let scroll_base = controller.line_scroll_byte_offset(line_number).unwrap_or(0).min(full_text.len());
    let slice = &full_text[scroll_base..];
    let segments = split_slice_with_inlay_hints(&full_text, slice, scroll_base, &hints, MAX_INLINE_INLAY_HINTS);
    if segments.is_empty() {
        return None;
    }
    let (seg_ordinal, local_byte) = segment_for_source_byte(&segments, cursor_in_slice);
    let row_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, 0);
    let key = LocalNodeKey::semantic(inlay_seg_node_key(row_key, seg_ordinal));
    ctx.text_caret_rect(key, local_byte)
}

/// Computes the caret rectangle inside a specific visual soft-wrap segment (`seg_idx >= 0`).
fn compute_ime_cursor_area_for_segment(
    ctx: &EventCtx<'_>,
    line_number: u64,
    seg_idx: u16,
    cursor_in_segment: usize,
) -> Option<Rect<Px>> {
    if seg_idx == 0 {
        return super::super::editor::compute_ime_cursor_area(ctx, line_number, cursor_in_segment);
    }
    let row_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, seg_idx);
    if let Some(rect) =
        ctx.text_caret_rect(LocalNodeKey::semantic(row_key.child(4)), cursor_in_segment)
    {
        return Some(rect);
    }
    if let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key.child(5))) {
        return Some(bounds);
    }
    if seg_idx > 0 {
        for probe in 0..MAX_WRAP_SEGMENTS_PER_LINE {
            let probe_key = kode_editor::visual_row_node_key(EDITOR_LINES_KEY, line_number, probe);
            if let Some(bounds) = ctx.node_bounds(LocalNodeKey::semantic(probe_key.child(5))) {
                return Some(bounds);
            }
        }
    }
    let row_key = EDITOR_LINES_KEY.child(EDITOR_ROW_KEY_BASE.saturating_add(line_number));
    ctx.text_caret_rect(LocalNodeKey::semantic(row_key.child(4)), cursor_in_segment)
        .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(5))))
        .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(row_key.child(3))))
}

/// Resolves the live Terminal cursor cell rectangle from active row bounds and column offset.
pub(super) fn terminal_caret_area(state: &WorkbenchState, ctx: &EventCtx<'_>) -> Option<Rect<Px>> {
    let cursor_info = state.controller.try_borrow().ok().and_then(|c| {
        let max_rows = c.terminal_visible_rows().clamp(
            1,
            crate::workbench_app::emit::bottom::MAX_TERMINAL_VISIBLE_ROWS,
        );
        let screen = c.terminal_slot().screen_view(max_rows);
        let (row, col) = screen.cursor?;
        let line = screen.lines.get(row).cloned().unwrap_or_default();
        Some((row, col, line))
    });
    if let Some((row, col, line)) = cursor_info {
        let row_node = TERMINAL_GRID_KEY
            .child(TERMINAL_ROW_KEY_BASE.saturating_add(row as u64))
            .child(2);
        let row_key = LocalNodeKey::semantic(row_node);
        let caret_byte = terminal_col_to_byte(&line, col).saturating_add(active_preedit_len(state));
        if let Some(rect) = ctx.text_caret_rect(row_key, caret_byte)
            && rect.size.height.0 > 0.0
        {
            return Some(rect);
        }
        if let Some(row_rect) = ctx.node_bounds(row_key) {
            let cell_w = TextMetrics::for_font_size_at_scale(
                f32::from(state.shell.settings.font_size.max(8)),
                state.shell.scale_factor as f32,
            )
            .cell_width_px();
            let x = row_rect.origin.x.0 + (col as f32) * cell_w;
            return Some(Rect::from_xywh(
                x,
                row_rect.origin.y.0,
                cell_w,
                row_rect.size.height.0,
            ));
        }
    }
    ctx.node_bounds(LocalNodeKey::semantic(TERMINAL_GRID_KEY))
}

/// Resolves the floating Find/Replace bar input caret rect for `FR-05` IME positioning.
pub(super) fn editor_find_caret_area(state: &WorkbenchState, ctx: &EventCtx<'_>) -> Option<Rect<Px>> {
    let find = &state.shell.w6.find_replace;
    let preedit_len = active_preedit_len(state);
    if find.replace_open && find.focus_replace {
        let byte = find.replacement.len().saturating_add(preedit_len);
        ctx.text_caret_rect(LocalNodeKey::semantic(FIND_REPLACE_KEY), byte)
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(FIND_REPLACE_KEY)))
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(FIND_CARD_KEY)))
    } else {
        let byte = find.query.len().saturating_add(preedit_len);
        ctx.text_caret_rect(LocalNodeKey::semantic(FIND_QUERY_TEXT_KEY), byte)
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(FIND_QUERY_BOX_KEY)))
            .or_else(|| ctx.node_bounds(LocalNodeKey::semantic(FIND_CARD_KEY)))
    }
}

/// Maps a terminal cell column inside `line` to its UTF-8 byte offset for shaped caret queries.
pub(super) fn terminal_col_to_byte(line: &str, target_col: usize) -> usize {
    let mut col = 0_usize;
    for (byte_idx, ch) in line.char_indices() {
        if col >= target_col {
            return byte_idx;
        }
        let mut buf = [0_u8; 4];
        col = col.saturating_add(crate::workbench_app::terminal::cluster_cell_width(
            ch.encode_utf8(&mut buf),
        ));
    }
    line.len()
}
