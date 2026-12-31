// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `Alt+Insert` `New` popup state and inline Explorer tree creation (`File`/`Directory`/`Rust File`).

use std::cell::RefCell;

use kpui::prelude::{NodeKey, SlotWriter};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use crate::explorer::name_input::{NameInputKeyAction, stem_selection_range};
use crate::icons::KodeIcon;
use crate::theme::metrics::TREE_ROW as ROW_HEIGHT_PX;
use crate::workbench_app::chrome::tokens::FILE_ICON_GRID_PX;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;

/// Entries offered by the compact `Alt+Insert` Explorer `New` popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NewPopupItem {
    File,
    Directory,
    RustFile,
}

impl NewPopupItem {
    /// Fixed keyboard-navigable display order for the `New` popup.
    pub(crate) const ALL: [Self; 3] = [Self::File, Self::Directory, Self::RustFile];

    /// Maps a menu row index (`0..3`) back to its popup action.
    #[must_use]
    pub(crate) const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::File),
            1 => Some(Self::Directory),
            2 => Some(Self::RustFile),
            _ => None,
        }
    }

    /// Returns the localized label for this popup entry.
    #[must_use]
    pub(crate) fn label(self) -> String {
        tr(match self {
            Self::File => "explorer-new-popup-file",
            Self::Directory => "explorer-new-popup-directory",
            Self::RustFile => "explorer-new-popup-rust-file",
        })
    }

    /// Returns the semantic icon rendered beside this popup entry.
    #[must_use]
    pub(crate) const fn icon(self) -> KodeIcon {
        match self {
            Self::File => KodeIcon::NewFile,
            Self::Directory => KodeIcon::NewFolder,
            Self::RustFile => KodeIcon::Code,
        }
    }
}

/// Anchored transient state for the compact `Alt+Insert` `New` popup.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NewPopupState {
    pub(crate) selected_index: usize,
    pub(crate) anchor_x_px: f32,
    pub(crate) anchor_y_px: f32,
    pub(crate) base_dir: String,
}

/// Active inline creation draft rendered directly inside the Explorer tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InlineCreateState {
    pub(crate) base_dir: String,
    pub(crate) is_dir: bool,
    pub(crate) rust_file: bool,
    text: String,
    cursor: usize,
    anchor: usize,
    pub(crate) error: Option<String>,
}

impl InlineCreateState {
    /// Initializes an inline draft; `RustFile` pre-seeds `untitled.rs` with stem selected.
    #[must_use]
    pub(crate) fn for_item(item: NewPopupItem, base_dir: String) -> Self {
        let (is_dir, rust_file, text) = match item {
            NewPopupItem::File => (false, false, String::new()),
            NewPopupItem::Directory => (true, false, String::new()),
            NewPopupItem::RustFile => (false, true, "untitled.rs".to_owned()),
        };
        let (anchor, cursor) = if rust_file {
            stem_selection_range(&text, false)
        } else {
            (0, text.len())
        };
        Self { base_dir, is_dir, rust_file, text, cursor, anchor, error: None }
    }

    /// Returns the ordered `(start, end)` byte selection range.
    #[must_use]
    pub(crate) const fn selection_range(&self) -> (usize, usize) {
        if self.anchor <= self.cursor { (self.anchor, self.cursor) } else { (self.cursor, self.anchor) }
    }

    /// Splits the draft into `(before, selected, after)` for inline highlight emission.
    #[must_use]
    pub(crate) fn selection_parts(&self) -> (&str, &str, &str) {
        let (start, end) = self.selection_range();
        (
            self.text.get(..start).unwrap_or(""),
            self.text.get(start..end).unwrap_or(""),
            self.text.get(end..).unwrap_or(""),
        )
    }

    /// Replaces the selection (or inserts at caret) with control-stripped text.
    pub(crate) fn insert_text(&mut self, input: &str) -> bool {
        let clean: String = input.chars().filter(|ch| !ch.is_control()).collect();
        if clean.is_empty() { return false; }
        let (start, end) = self.selection_range();
        self.text.replace_range(start..end, &clean);
        self.cursor = start + clean.len();
        self.anchor = self.cursor;
        self.error = None;
        true
    }

    /// Handles editing and navigation keys inside the inline creation row.
    pub(crate) fn apply_virtual_key(&mut self, vk: u32, modifiers: u16) -> NameInputKeyAction {
        let shift = (modifiers & 1) != 0;
        let ctrl = (modifiers & 2) != 0;
        match vk {
            0x1B => NameInputKeyAction::Cancel,
            0x0D => NameInputKeyAction::Confirm,
            0x41 if ctrl => { self.anchor = 0; self.cursor = self.text.len(); NameInputKeyAction::Updated }
            0x25 => { self.move_left(shift); NameInputKeyAction::Updated }
            0x27 => { self.move_right(shift); NameInputKeyAction::Updated }
            0x24 => { self.cursor = 0; if !shift { self.anchor = 0; } NameInputKeyAction::Updated }
            0x23 => { self.cursor = self.text.len(); if !shift { self.anchor = self.cursor; } NameInputKeyAction::Updated }
            0x08 => { self.delete_step(false); NameInputKeyAction::Updated }
            0x2E => { self.delete_step(true); NameInputKeyAction::Updated }
            _ => NameInputKeyAction::Ignored,
        }
    }

    /// Resolves the target entry name, auto-appending `.rs` when `rust_file` lacks an extension.
    #[must_use]
    pub(crate) fn resolved_name(&self) -> String {
        resolve_new_entry_name(&self.text, self.rust_file)
    }

    fn move_left(&mut self, extend: bool) {
        let (start, end) = self.selection_range();
        if !extend && start != end {
            self.cursor = start;
            self.anchor = start;
            return;
        }
        self.cursor = self.text.get(..self.cursor)
            .and_then(|p| p.char_indices().next_back().map(|(i, _)| i))
            .unwrap_or(0);
        if !extend { self.anchor = self.cursor; }
    }

    fn move_right(&mut self, extend: bool) {
        let (start, end) = self.selection_range();
        if !extend && start != end {
            self.cursor = end;
            self.anchor = end;
            return;
        }
        let next = self.text.get(self.cursor..)
            .and_then(|r| r.chars().next().map(|ch| self.cursor + ch.len_utf8()))
            .unwrap_or(self.text.len());
        self.cursor = next;
        if !extend { self.anchor = self.cursor; }
    }

    fn delete_step(&mut self, forward: bool) {
        let (start, end) = self.selection_range();
        if start != end {
            self.text.replace_range(start..end, "");
            self.cursor = start;
            self.anchor = start;
            self.error = None;
            return;
        }
        if !forward && self.cursor > 0 {
            let prev = self.text.get(..self.cursor)
                .and_then(|p| p.char_indices().next_back().map(|(i, _)| i))
                .unwrap_or(0);
            self.text.replace_range(prev..self.cursor, "");
            self.cursor = prev;
            self.anchor = prev;
            self.error = None;
        } else if forward && self.cursor < self.text.len() {
            let next = self.text.get(self.cursor..)
                .and_then(|r| r.chars().next().map(|ch| self.cursor + ch.len_utf8()))
                .unwrap_or(self.text.len());
            self.text.replace_range(self.cursor..next, "");
            self.anchor = self.cursor;
            self.error = None;
        }
    }
}

/// Normalizes `raw` and appends `.rs` for `RustFile` when the leaf name omits an extension.
#[must_use]
pub(crate) fn resolve_new_entry_name(raw: &str, rust_file: bool) -> String {
    let trimmed = raw.trim().replace('\\', "/");
    let stripped = trimmed.trim_end_matches('/');
    if !rust_file || stripped.is_empty() { return trimmed; }
    let leaf = stripped.rsplit('/').next().unwrap_or(stripped);
    if leaf.contains('.') { stripped.to_owned() } else { format!("{stripped}.rs") }
}

thread_local! {
    static NEW_POPUP_STATE: RefCell<Option<NewPopupState>> = const { RefCell::new(None) };
    static INLINE_CREATE_STATE: RefCell<Option<InlineCreateState>> = const { RefCell::new(None) };
}

/// Opens the compact `New` popup anchored near the selected Explorer row.
pub(crate) fn open_new_popup(base_dir: String, anchor_x_px: f32, anchor_y_px: f32) {
    NEW_POPUP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(NewPopupState {
            selected_index: 0,
            anchor_x_px,
            anchor_y_px,
            base_dir,
        });
    });
}

/// Closes the compact `New` popup and returns whether it was open.
pub(crate) fn close_new_popup() -> bool {
    NEW_POPUP_STATE.with(|cell| cell.borrow_mut().take().is_some())
}

/// Returns a lightweight hash of the thread-local `New` popup for `ImpactSnapshot` invalidation.
#[must_use]
pub(crate) fn new_popup_impact_hash() -> u64 {
    NEW_POPUP_STATE.with(|cell| {
        cell.borrow().as_ref().map_or(0, |p| {
            let mut h = 0x9E37_79B9_7F4A_7C15_u64 ^ (1 + p.selected_index as u64);
            h = h.rotate_left(7) ^ u64::from(p.anchor_x_px.to_bits());
            h = h.rotate_left(7) ^ u64::from(p.anchor_y_px.to_bits());
            for &b in p.base_dir.as_bytes() { h = h.rotate_left(5) ^ u64::from(b); }
            h
        })
    })
}

/// Returns a lightweight hash of the thread-local inline creation row for `ImpactSnapshot`.
#[must_use]
pub(crate) fn inline_create_impact_hash() -> u64 {
    INLINE_CREATE_STATE.with(|cell| {
        cell.borrow().as_ref().map_or(0, |d| {
            let mut h = 0xBF58_476D_1CE4_E5B9_u64
                ^ (1 + (d.is_dir as u64) + ((d.rust_file as u64) << 1))
                ^ ((d.cursor as u64) << 16) ^ ((d.anchor as u64) << 32);
            for &b in d.base_dir.as_bytes() { h = h.rotate_left(5) ^ u64::from(b); }
            for &b in d.text.as_bytes() { h = h.rotate_left(5) ^ u64::from(b); }
            if let Some(err) = d.error.as_deref() {
                for &b in err.as_bytes() { h = h.rotate_left(3) ^ u64::from(b); }
            }
            h
        })
    })
}

/// Returns a snapshot of the active `New` popup state.
#[must_use]
pub(crate) fn snapshot_new_popup() -> Option<NewPopupState> {
    NEW_POPUP_STATE.with(|cell| cell.borrow().clone())
}

/// Moves the `New` popup selection cyclically up or down.
pub(crate) fn move_new_popup_selection(down: bool) -> bool {
    NEW_POPUP_STATE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(popup) = guard.as_mut() else { return false; };
        let len = NewPopupItem::ALL.len();
        popup.selected_index = if down {
            (popup.selected_index + 1) % len
        } else {
            (popup.selected_index + len - 1) % len
        };
        true
    })
}

/// Begins inline Explorer tree creation for `item` under `base_dir`.
pub(crate) fn open_inline_create(item: NewPopupItem, base_dir: String) {
    INLINE_CREATE_STATE.with(|cell| {
        *cell.borrow_mut() = Some(InlineCreateState::for_item(item, base_dir));
    });
}

/// Cancels any active inline Explorer creation session, returning whether one was open.
pub(crate) fn close_inline_create() -> bool {
    INLINE_CREATE_STATE.with(|cell| cell.borrow_mut().take().is_some())
}

/// Returns a snapshot of the active inline Explorer creation draft.
#[must_use]
pub(crate) fn snapshot_inline_create() -> Option<InlineCreateState> {
    INLINE_CREATE_STATE.with(|cell| cell.borrow().clone())
}

/// Mutates the active inline Explorer creation draft in place.
pub(crate) fn with_inline_create_mut<R>(f: impl FnOnce(&mut InlineCreateState) -> R) -> Option<R> {
    INLINE_CREATE_STATE.with(|cell| cell.borrow_mut().as_mut().map(f))
}

/// Emits the active inline creation row positioned at `(pill_x, pill_y)` inside the Explorer tree.
pub(super) fn emit_inline_create_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    draft: &InlineCreateState,
    pill: (f32, f32, f32, f32),
) {
    let (pill_x, pill_y, pill_w, pill_h) = pill;
    let hint = if draft.rust_file {
        "module.rs"
    } else if draft.is_dir {
        "new_folder"
    } else {
        "new_file"
    };
    let (icon_src, icon_style) = crate::icons::theme::resolve_entry_icon(
        context.shell.settings.v5.icon_theme.as_str(),
        context.styles,
        hint,
        if draft.is_dir {
            crate::icons::file_icons::EntryKind::FolderCollapsed
        } else {
            crate::icons::file_icons::EntryKind::File
        },
    );
    writer.begin_container(node, context.styles.shell.dock.explorer_row_selected);
    if let Ok(ov) = LayoutOverride::new_checked(
        pill_w,
        pill_h.max(ROW_HEIGHT_PX - 2.0),
        pill_x,
        pill_y,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H | LayoutOverrideFlags::LOCAL_OFFSET,
    ) {
        writer.set_layout_override(ov);
    }
    writer.icon_source(node.child(1), icon_src, icon_style);
    if let Ok(ov) = LayoutOverride::new_checked(
        FILE_ICON_GRID_PX,
        FILE_ICON_GRID_PX,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    let (before, selected, after) = draft.selection_parts();
    super::inline_widgets::emit_inline_name_input(
        writer,
        context,
        node.child(2),
        before,
        selected,
        after,
        draft.error.as_deref(),
    );
    writer.end();
}

/// Resolves the target directory for `New` actions from the cached Explorer tree.
pub(crate) fn selected_create_base_dir(state: &crate::workbench_app::messages::WorkbenchState) -> String {
    let Ok(c) = state.controller.try_borrow() else { return String::new(); };
    let Some(sel) = c.explorer_selected_paths().into_iter().next() else { return String::new(); };
    let clean = sel.trim().replace('\\', "/").trim_matches('/').to_owned();
    if clean.is_empty() { return String::new(); }
    let is_dir = c.with_explorer_projected_rows("", |rows| rows.iter().find(|r| r.path == clean).map(|r| r.has_children)).unwrap_or(false);
    if is_dir { clean } else { clean.rsplit_once('/').map_or_else(String::new, |(p, _)| p.to_owned()) }
}

/// Opens the `Alt+Insert` compact `New` popup anchored near the selected Explorer row.
pub(crate) fn open_for_state(state: &crate::workbench_app::messages::WorkbenchState) {
    use crate::theme::metrics::{STRIPE_W, TOP_BAR, TREE_ROW};
    use crate::workbench_app::geometry::PANEL_HEADER_H;
    let base_dir = selected_create_base_dir(state);
    let filter_h = crate::explorer::viewport::filter_height_px(state.shell.w6.explorer_filter_open);
    let selected_idx = state.controller.try_borrow().ok()
        .and_then(|c| c.selected_explorer_row_index(state.shell.w6.active_explorer_filter()))
        .unwrap_or(0);
    let visible_row = selected_idx.saturating_sub(state.shell.w6.scroll.explorer);
    let min_y = TOP_BAR + PANEL_HEADER_H;
    let max_y = (state.shell.viewport_height - 120.0).max(min_y);
    let anchor_y = (min_y + filter_h + visible_row as f32 * TREE_ROW + TREE_ROW).clamp(min_y, max_y);
    open_new_popup(base_dir, STRIPE_W + 24.0, anchor_y);
}

/// Activates popup entry `index` and transitions straight into inline tree creation.
pub(crate) fn select_item(index: usize) -> bool {
    let Some(item) = NewPopupItem::from_index(index) else { return false; };
    let Some(popup) = NEW_POPUP_STATE.with(|cell| cell.borrow_mut().take()) else { return false; };
    open_inline_create(item, popup.base_dir);
    true
}

/// Handles `Up`/`Down`/`Enter`/`Escape`/`Alt+Insert` while the `New` popup is open.
pub(crate) fn handle_popup_key(
    vk: u32,
    modifiers: u16,
    mod_alt: u16,
) -> Option<bool> {
    let popup = snapshot_new_popup()?;
    match vk {
        0x26 => { let _ = move_new_popup_selection(false); Some(true) }
        0x28 => { let _ = move_new_popup_selection(true); Some(true) }
        0x0D => { let _ = select_item(popup.selected_index); Some(true) }
        0x1B => { let _ = close_new_popup(); Some(true) }
        0x2D if modifiers == mod_alt => { let _ = close_new_popup(); Some(true) }
        _ => Some(true),
    }
}

/// Handles key events inside the active inline Explorer creation row.
pub(crate) fn handle_create_key(
    state: &mut crate::workbench_app::messages::WorkbenchState,
    vk: u32,
    modifiers: u16,
) -> Option<bool> {
    let action = with_inline_create_mut(|draft| draft.apply_virtual_key(vk, modifiers))?;
    match action {
        NameInputKeyAction::Ignored => Some(false),
        NameInputKeyAction::Updated | NameInputKeyAction::CopySelection => Some(true),
        NameInputKeyAction::Cancel => { let _ = close_inline_create(); Some(true) }
        NameInputKeyAction::Confirm => {
            confirm_inline_create(state);
            Some(true)
        }
    }
}

/// Handles committed text (including IME) inside the active inline Explorer creation row.
pub(crate) fn handle_create_text(text: &str) -> Option<bool> {
    with_inline_create_mut(|draft| draft.insert_text(text))
}

/// Validates and creates the drafted entry on disk, retaining inline errors on failure.
fn confirm_inline_create(state: &mut crate::workbench_app::messages::WorkbenchState) {
    let Some(draft) = snapshot_inline_create() else { return; };
    let name = draft.resolved_name();
    let res = state.controller.try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| {
            let created = c.create_entry(&draft.base_dir, &name, draft.is_dir)?;
            c.invalidate_quick_open_index();
            c.select_explorer_path(created.clone());
            Ok(created)
        });
    match res {
        Ok(_) => { let _ = close_inline_create(); }
        Err(err) => {
            let _ = with_inline_create_mut(|active| active.error = Some(err.clone()));
            state.shell.notice = Some(err);
        }
    }
}

/// Unwinds `New` popup, inline creation, or active `Ctrl+X` cut dimming on `Escape`.
pub(crate) fn try_handle_escape(state: &mut crate::workbench_app::messages::WorkbenchState) -> bool {
    if close_new_popup() || close_inline_create() {
        return true;
    }
    let speed_search_active = state.controller.try_borrow().ok()
        .is_some_and(|c| c.explorer_speed_search().is_active());
    if speed_search_active {
        return false;
    }
    if state.shell.w6.explorer_tree_focused && state.shell.w6.explorer_clipboard_cut {
        state.shell.w6.explorer_clipboard_cut = false;
        state.shell.w6.explorer_clipboard_count = 0;
        super::inline_widgets::set_cut_paths_mirror(Vec::new());
        if let Ok(mut c) = state.controller.try_borrow_mut() {
            let expected_gen = c.workspace_gen();
            let _ = c.explorer_ops_mut().stage_clipboard_roots(
                crate::explorer::ops::ExplorerClipboardMode::Copy,
                &[],
                expected_gen,
            );
        }
        return true;
    }
    false
}
