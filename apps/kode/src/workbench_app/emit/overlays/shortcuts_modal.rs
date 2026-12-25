// @author kongweiguang
#![deny(unsafe_code)]

//! Searchable keyboard shortcut cheat sheet modal (`Ctrl+K Ctrl+S`).

mod styles;

use kpui::prelude::{BoundAction, IconId, NodeKey, SlotWriter};

pub(crate) use self::styles::ShortcutsModalStyles;
use super::super::common::{RenderContext, command_action, key, spacer};
use crate::workbench_app::messages::Command;

/// Canonical shortcut groups displayed in order inside the cheat sheet modal.
pub(crate) const SHORTCUT_CATEGORIES: &[&str] = &[
    "编辑器",
    "导航",
    "搜索",
    "Git / 差异",
    "面板",
    "终端",
    "设置",
    "LSP",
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
    entry("编辑器", "保存当前文件", "Ctrl+S"),
    entry("编辑器", "新建文件", "Ctrl+N"),
    entry("编辑器", "关闭当前标签页", "Ctrl+W"),
    entry("编辑器", "撤销", "Ctrl+Z"),
    entry("编辑器", "重做", "Ctrl+Shift+Z"),
    entry("编辑器", "在当前文件中查找", "Ctrl+F"),
    entry("编辑器", "在当前文件中替换", "Ctrl+H"),
    entry("编辑器", "查找下一个 / 上一个", "Enter / Shift+Enter"),
    entry("编辑器", "重命名文件或目录", "F2"),
    // Navigation
    entry("导航", "快速打开文件", "Ctrl+P"),
    entry("导航", "跳转到指定行与列", "Ctrl+G"),
    entry("导航", "打开命令面板", "Ctrl+Shift+P"),
    entry("导航", "跳转到文档符号", "Ctrl+Shift+O"),
    entry("导航", "打开快捷键速查", "Ctrl+K Ctrl+S"),
    // Search
    entry("搜索", "全局搜索", "Ctrl+Shift+F"),
    entry("搜索", "全局查找与替换", "Ctrl+Shift+H"),
    entry("搜索", "切换区分大小写", "Alt+C"),
    entry("搜索", "切换全词匹配", "Alt+W"),
    entry("搜索", "切换正则表达式", "Alt+R"),
    // Git / Diff
    entry("Git / 差异", "打开 Git 提交面板", "Ctrl+K"),
    entry("Git / 差异", "更新项目 (Pull)", "Ctrl+T"),
    entry("Git / 差异", "推送当前分支", "Ctrl+Shift+K"),
    entry("Git / 差异", "差异视图下一处变更块", "Shift+F7"),
    entry("Git / 差异", "差异视图上一处变更块", "F7"),
    entry("Git / 差异", "从差异跳转到源码", "F4"),
    // Panels
    entry("面板", "切换左侧面板", "Ctrl+B"),
    entry("面板", "切换底部面板", "Ctrl+J"),
    entry("面板", "关闭弹窗或返回编辑器", "Esc"),
    // Terminal
    entry("终端", "切换终端面板", "Ctrl+J"),
    entry("终端", "复制终端选中文本", "Ctrl+Shift+C"),
    entry("终端", "粘贴到终端", "Ctrl+Shift+V"),
    // Settings
    entry("设置", "打开设置", "Ctrl+,"),
    entry("设置", "打开快捷键速查", "Ctrl+K Ctrl+S"),
    // LSP
    entry("LSP", "触发代码补全", "Ctrl+Space"),
    entry("LSP", "跳转到定义", "F12"),
    entry("LSP", "查看悬停提示与诊断", "Ctrl+K Ctrl+I"),
    entry("LSP", "关闭补全或悬停卡片", "Esc"),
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
                entry.label.to_ascii_lowercase().contains(&needle)
                    || entry.category.to_ascii_lowercase().contains(&needle)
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
    writer.on_click(dismiss);
    writer.begin_container(card, styles.card);
    writer.on_click(command_action(context, Command::Noop));

    emit_header(writer, context, styles, card.child(1), dismiss);
    emit_search_box(writer, context, styles, card.child(2), &state.query);
    let (shown_start, shown_end, total_items) =
        emit_grouped_entries(writer, context, styles, card.child(3), state);
    if total_items > MAX_MODAL_VISIBLE_ITEMS {
        let hint = format!(
            "Esc 关闭 · ↑↓/滚轮翻页 · 显示 {shown_start}-{shown_end} / 共 {total_items} 行"
        );
        writer.text_styled(card.child(4), context.styles.text.dim, &hint);
    } else {
        writer.text_static(
            card.child(4),
            context.styles.text.dim,
            "Esc 关闭 · Ctrl+K Ctrl+S 打开快捷键速查",
        );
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
        writer.text_static(node.child(1), context.styles.text.title, "快捷键速查");
        spacer(writer, context, node.child(2));
        writer.container(node.child(3), styles.chord_pill, |writer| {
            writer.text_static(node.child(4), context.styles.text.muted, "Ctrl+K Ctrl+S");
        });
        writer.begin_container(node.child(5), styles.close_btn);
        writer.on_click(dismiss);
        writer.icon(node.child(6), IconId::Close, styles.row_ink);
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
        writer.icon(node.child(1), IconId::Search, context.styles.text.muted);
        if query.is_empty() {
            writer.text_static(
                node.child(2),
                context.styles.text.dim,
                "输入命令名称、分类或快捷键…",
            );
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
        writer.text_static(node.child(1), context.styles.text.dim, "未找到匹配的快捷键");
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
                    writer.container(item_key, styles.category_header, |writer| {
                        writer.text_static(item_key.child(1), context.styles.text.accent, category);
                    });
                }
                ModalRowItem::Entry(entry) => {
                    writer.container(item_key, styles.row, |writer| {
                        writer.text_static(item_key.child(1), styles.row_ink, entry.label);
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
