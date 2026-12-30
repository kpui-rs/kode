// @author kongweiguang
#![deny(unsafe_code)]

//! Searchable keyboard shortcut cheat sheet modal (`Ctrl+K Ctrl+S`).

mod styles;

use crate::icons::KodeIcon;
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

pub(crate) use self::styles::ShortcutsModalStyles;
use super::super::common::{RenderContext, command_action, key, spacer};
use crate::workbench_app::messages::Command;

/// Canonical shortcut groups displayed in order inside the cheat sheet modal.
pub(crate) const SHORTCUT_CATEGORIES: &[&str] = &[
    "common-shortcuts-cat-editor",
    "common-shortcuts-cat-nav",
    "common-shortcuts-cat-search",
    "common-shortcuts-cat-git",
    "common-shortcuts-cat-panels",
    "common-shortcuts-cat-terminal",
    "common-shortcuts-cat-settings",
    "common-shortcuts-cat-lsp",
];

/// One static entry inside the searchable shortcut catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutEntry {
    pub(crate) category: &'static str,
    pub(crate) label: &'static str,
    pub(crate) chord: &'static str,
}

const fn entry(category: &'static str, label: &'static str, chord: &'static str) -> ShortcutEntry {
    ShortcutEntry {
        category,
        label,
        chord,
    }
}

/// Complete workbench shortcut cheat sheet catalog covering all 8 functional areas.
pub(crate) const SHORTCUT_CATALOG: &[ShortcutEntry] = &[
    // Editor
    entry("common-shortcuts-cat-editor", "common-sc-save-file", "Ctrl+S"),
    entry("common-shortcuts-cat-editor", "common-sc-new-file", "Ctrl+N"),
    entry("common-shortcuts-cat-editor", "common-sc-close-tab", "Ctrl+W"),
    entry("common-shortcuts-cat-editor", "common-sc-undo", "Ctrl+Z"),
    entry("common-shortcuts-cat-editor", "common-sc-redo", "Ctrl+Shift+Z"),
    entry("common-shortcuts-cat-editor", "common-sc-find-in-file", "Ctrl+F"),
    entry("common-shortcuts-cat-editor", "common-sc-replace-in-file", "Ctrl+H"),
    entry("common-shortcuts-cat-editor", "common-sc-find-next-prev", "Enter / Shift+Enter"),
    entry("common-shortcuts-cat-editor", "common-sc-rename-entry", "F2"),
    // Navigation
    entry("common-shortcuts-cat-nav", "common-sc-quick-open", "Ctrl+P"),
    entry("common-shortcuts-cat-nav", "common-sc-goto-line", "Ctrl+G"),
    entry("common-shortcuts-cat-nav", "common-sc-command-palette", "Ctrl+Shift+P"),
    entry("common-shortcuts-cat-nav", "common-sc-goto-symbol", "Ctrl+Shift+O"),
    entry("common-shortcuts-cat-nav", "common-sc-open-shortcuts", "Ctrl+K Ctrl+S"),
    // Search
    entry("common-shortcuts-cat-search", "common-sc-global-search", "Ctrl+Shift+F"),
    entry("common-shortcuts-cat-search", "common-sc-global-replace", "Ctrl+Shift+H"),
    entry("common-shortcuts-cat-search", "common-sc-toggle-case", "Alt+C"),
    entry("common-shortcuts-cat-search", "common-sc-toggle-whole-word", "Alt+W"),
    entry("common-shortcuts-cat-search", "common-sc-toggle-regex", "Alt+R"),
    // Git / Diff
    entry("common-shortcuts-cat-git", "common-sc-open-commit", "Ctrl+K"),
    entry("common-shortcuts-cat-git", "common-sc-update-project", "Ctrl+T"),
    entry("common-shortcuts-cat-git", "common-sc-push-branch", "Ctrl+Shift+K"),
    entry("common-shortcuts-cat-git", "common-sc-diff-next-hunk", "Shift+F7"),
    entry("common-shortcuts-cat-git", "common-sc-diff-prev-hunk", "F7"),
    entry("common-shortcuts-cat-git", "common-sc-diff-jump-source", "F4"),
    // Panels
    entry("common-shortcuts-cat-panels", "common-sc-toggle-left-dock", "Ctrl+B"),
    entry("common-shortcuts-cat-panels", "common-sc-toggle-bottom-dock", "Ctrl+J"),
    entry("common-shortcuts-cat-panels", "common-sc-close-overlay", "Esc"),
    // Terminal
    entry("common-shortcuts-cat-terminal", "common-sc-toggle-terminal", "Ctrl+J"),
    entry("common-shortcuts-cat-terminal", "common-sc-term-copy", "Ctrl+Shift+C"),
    entry("common-shortcuts-cat-terminal", "common-sc-term-paste", "Ctrl+Shift+V"),
    // Settings
    entry("common-shortcuts-cat-settings", "common-sc-open-settings", "Ctrl+,"),
    entry("common-shortcuts-cat-settings", "common-sc-open-shortcuts", "Ctrl+K Ctrl+S"),
    // LSP
    entry("common-shortcuts-cat-lsp", "common-sc-lsp-complete", "Ctrl+Space"),
    entry("common-shortcuts-cat-lsp", "common-sc-lsp-goto-def", "F12"),
    entry("common-shortcuts-cat-lsp", "common-sc-lsp-hover", "Ctrl+K Ctrl+I"),
    entry("common-shortcuts-cat-lsp", "common-sc-lsp-close-popup", "Esc"),
];

/// Strict visual row cap (headers + entries) so the modal never overflows its 540px card.
pub(crate) const MAX_MODAL_VISIBLE_ITEMS: usize = 13;

/// Modal open flag, live search query, and scroll offset for the cheat sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ShortcutsModalState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) scroll_offset: usize,
}

impl ShortcutsModalState {
    /// Creates a closed shortcut modal with an empty query.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Opens the shortcut cheat sheet modal reset to the top row.
    pub(crate) fn open(&mut self) {
        self.open = true;
        self.scroll_offset = 0;
    }

    /// Closes the modal, clears any active search filter, and resets scroll.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.scroll_offset = 0;
    }

    /// Returns whether the modal is currently displayed.
    #[must_use]
    pub(crate) const fn is_open(&self) -> bool {
        self.open
    }

    /// Replaces the active search filter query and resets scroll to the top.
    pub(crate) fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.scroll_offset = 0;
    }

    /// Scrolls the flattened shortcut list by `delta` rows, clamped within valid bounds.
    pub(crate) fn scroll_by(&mut self, delta: isize) -> bool {
        let total = self.visual_items().len();
        let max_offset = total.saturating_sub(MAX_MODAL_VISIBLE_ITEMS);
        let next = if delta.is_negative() {
            self.scroll_offset.saturating_sub(delta.unsigned_abs())
        } else {
            self.scroll_offset
                .saturating_add(delta as usize)
                .min(max_offset)
        };
        let changed = next != self.scroll_offset;
        self.scroll_offset = next;
        changed
    }

    /// Builds the ordered flat list of category headers and matching shortcut entries.
    fn visual_items(&self) -> Vec<ModalRowItem> {
        let entries = self.filtered_entries();
        let mut items = Vec::new();
        for &category in SHORTCUT_CATEGORIES {
            let group: Vec<&'static ShortcutEntry> = entries
                .iter()
                .copied()
                .filter(|entry| entry.category == category)
                .collect();
            if group.is_empty() {
                continue;
            }
            items.push(ModalRowItem::Header(category));
            for entry in group {
                items.push(ModalRowItem::Entry(entry));
            }
        }
        items
    }

    /// Returns matching entries across category, label, and chord using case-insensitive substring match.
    #[must_use]
    pub(crate) fn filtered_entries(&self) -> Vec<&'static ShortcutEntry> {
        let needle = self.query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return SHORTCUT_CATALOG.iter().collect();
        }
        SHORTCUT_CATALOG
            .iter()
            .filter(|entry| {
                let label = crate::workbench_app::i18n::tr(entry.label);
                let category = crate::workbench_app::i18n::tr(entry.category);
                label.to_ascii_lowercase().contains(&needle)
                    || category.to_ascii_lowercase().contains(&needle)
                    || entry.chord.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }
}

/// Emits the centered Shortcut Cheat Sheet modal with scrim, live filter, and grouped sections.
pub(crate) fn emit_shortcuts_modal(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &ShortcutsModalStyles,
    state: &ShortcutsModalState,
    dismiss: BoundAction,
) {
    if !state.open {
        return;
    }
    let scrim = key("kode/shortcuts_modal/scrim");
    let card = key("kode/shortcuts_modal/card");
    writer.begin_container(scrim, context.styles.shell.controls.scrim);
    super::mark_scrim_a11y(writer);
    let _ = kpui::kit::Anchored::apply_box(writer, 0.0, 0.0, context.viewport.width.0.max(1.0), context.viewport.height.0.max(1.0));
    writer.on_click(dismiss);
    writer.begin_container(card, styles.card);
    writer.on_click(command_action(context, Command::Noop));

    emit_header(writer, context, styles, card.child(1), dismiss);
    emit_search_box(writer, context, styles, card.child(2), &state.query);
    let (shown_start, shown_end, total_items) =
        emit_grouped_entries(writer, context, styles, card.child(3), state);
    if total_items > MAX_MODAL_VISIBLE_ITEMS {
        let hint = crate::workbench_app::i18n::tr_args(
            "common-shortcuts-hint-paged",
            &[
                ("start", kode_core::i18n::ArgValue::Int(shown_start as i64)),
                ("end", kode_core::i18n::ArgValue::Int(shown_end as i64)),
                ("total", kode_core::i18n::ArgValue::Int(total_items as i64)),
            ],
        );
        writer.text_styled(card.child(4), context.styles.text.dim, &hint);
    } else {
        let hint = crate::workbench_app::i18n::tr("common-shortcuts-hint-short");
        writer.text_styled(card.child(4), context.styles.text.dim, &hint);
    }
    writer.end();
    writer.end();
}

enum ModalRowItem {
    Header(&'static str),
    Entry(&'static ShortcutEntry),
}

/// Emits modal title, chord indicator, and clickable close button.
fn emit_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &ShortcutsModalStyles,
    node: NodeKey,
    dismiss: BoundAction,
) {
    writer.container(node, context.styles.shell.frame.fit_row, |writer| {
        let title = crate::workbench_app::i18n::tr("common-shortcuts-title");
        writer.text_styled(node.child(1), context.styles.text.title, &title);
        spacer(writer, context, node.child(2));
        writer.container(node.child(3), styles.chord_pill, |writer| {
            writer.text_static(node.child(4), context.styles.text.muted, "Ctrl+K Ctrl+S"); // I18N-ALLOW: shortcut chord
        });
        writer.begin_container(node.child(5), styles.close_btn);
        writer.on_click(dismiss);
        writer.icon_source(node.child(6), KodeIcon::Close.source(), styles.row_ink);
        writer.end();
    });
}

/// Emits the live filter bar showing current query text or localized placeholder.
fn emit_search_box(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &ShortcutsModalStyles,
    node: NodeKey,
    query: &str,
) {
    writer.container(node, styles.search_box, |writer| {
        writer.icon_source(node.child(1), KodeIcon::Search.source(), context.styles.text.muted);
        if query.is_empty() {
            let ph = crate::workbench_app::i18n::tr("common-shortcuts-search-placeholder");
            writer.text_styled(node.child(2), context.styles.text.dim, &ph);
        } else {
            let trimmed: String = query.chars().take(64).collect();
            writer.text_styled(node.child(2), context.styles.text.body, &trimmed);
        }
    });
}

/// Emits a strictly bounded window of filtered shortcut rows so nothing overflows the card.
fn emit_grouped_entries(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &ShortcutsModalStyles,
    node: NodeKey,
    state: &ShortcutsModalState,
) -> (usize, usize, usize) {
    let items = state.visual_items();
    if items.is_empty() {
        let empty = crate::workbench_app::i18n::tr("common-shortcuts-empty");
        writer.text_styled(node.child(1), context.styles.text.dim, &empty);
        return (0, 0, 0);
    }
    let total = items.len();
    let max_offset = total.saturating_sub(MAX_MODAL_VISIBLE_ITEMS);
    let start = state.scroll_offset.min(max_offset);
    let end = start.saturating_add(MAX_MODAL_VISIBLE_ITEMS).min(total);
    writer.container(node, context.styles.shell.dock.body, |writer| {
        for (idx, item) in items[start..end].iter().enumerate() {
            let item_key = node.child(10 + idx as u64);
            match item {
                ModalRowItem::Header(category) => {
                    let cat_label = crate::workbench_app::i18n::tr(category);
                    writer.container(item_key, styles.category_header, |writer| {
                        writer.text_styled(item_key.child(1), context.styles.text.accent, &cat_label);
                    });
                }
                ModalRowItem::Entry(entry) => {
                    let label = crate::workbench_app::i18n::tr(entry.label);
                    writer.container(item_key, styles.row, |writer| {
                        writer.text_styled(item_key.child(1), styles.row_ink, &label);
                        writer.container(item_key.child(2), styles.chord_pill, |writer| {
                            writer.text_static(
                                item_key.child(3),
                                context.styles.text.muted,
                                entry.chord,
                            );
                        });
                    });
                }
            }
        }
    });
    (start + 1, end, total)
}

#[cfg(test)]
mod tests;
