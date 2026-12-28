// @author kongweiguang
#![deny(unsafe_code)]

//! Dual-source LSP+AST Outline emitter (`Alt+7` `288px` Right Dock / collapsible Project Bottom).

mod model;

#[cfg(test)]
pub(crate) use self::model::{
    OUTLINE_PROJECT_BOTTOM_MIN_H_PX, OutlineSourceKind, matches_initialism_fuzzy,
};
use self::model::{
    FlatOutlineRow, OUTLINE_ICON_PX, OUTLINE_RIGHT_DOCK_W_PX, OutlineNode, OutlineState,
};

use kpui::prelude::{NodeKey, SlotWriter};

use super::super::common::{RenderContext, key, spacer};
use crate::icons::KodeIcon;
use crate::theme::metrics::{TREE_INDENT, TREE_ROW};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::shell_state::ListViewport;

use crate::workbench_app::chrome::tokens::OUTLINE_HEADER_OVERHEAD_PX;

/// Dynamically formats `(kind_with_gap, truncated_name, line_suffix)` from live dock width.
#[must_use]
pub(crate) fn format_outline_row_dynamic(
    kind: &str,
    name: &str,
    line: u64,
    depth: usize,
    available_width_px: f32,
) -> (String, String, String) {
    let kind_label = format!("{kind} ");
    let line_label = format!(":{line}");
    let indent_px = depth as f32 * TREE_INDENT;
    let fixed_px = indent_px + OUTLINE_ICON_PX + 20.0;
    let char_w = crate::workbench_app::font_metrics::ui_char_width_px(
        crate::workbench_app::chrome::tokens::META_FONT,
        true,
    );
    let total_chars =
        ((available_width_px - fixed_px).max(80.0) / char_w).floor() as usize;
    let reserved = kind_label.chars().count() + line_label.chars().count() + 1;
    let max_name = total_chars.saturating_sub(reserved).max(8);
    (kind_label, truncate_chars(name, max_name), line_label)
}

/// Maps a symbol kind label to its open `KodeIcon` vector source.
#[must_use]
pub(crate) const fn symbol_kind_icon(kind: &str) -> KodeIcon {
    match kind.as_bytes() {
        b"fn" | b"method" => KodeIcon::Code,
        b"struct" | b"class" | b"interface" | b"trait" => KodeIcon::Tag,
        b"enum" | b"type" | b"const" => KodeIcon::Outline,
        b"impl" => KodeIcon::Sliders,
        b"mod" => KodeIcon::Folder,
        _ => KodeIcon::File,
    }
}

/// Converts a decoded hierarchical LSP symbol tree into persistent `OutlineNode` entries.
fn convert_lsp_symbols(symbols: &[kode_lsp::LspDocumentSymbol], prefix: &str) -> Vec<OutlineNode> {
    symbols
        .iter()
        .enumerate()
        .map(|(idx, sym)| {
            let id = format!("{prefix}/{}::{}@{}:{}", sym.kind, sym.name, sym.line, idx);
            let children = convert_lsp_symbols(&sym.children, &id);
            OutlineNode {
                id,
                name: sym.name.clone(),
                kind: sym.kind.clone(),
                line: sym.line,
                col: sym.col,
                children,
            }
        })
        .collect()
}

/// Emits the live Structure/Outline dock using `OutlineState`, dynamic width ellipsis, and `LSP`/`AST` badge.
pub(crate) fn emit_outline(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    let node = key("kode/outline");
    let local_nodes: Vec<OutlineNode> = context
        .view
        .outline
        .iter()
        .enumerate()
        .map(|(idx, sym)| OutlineNode {
            id: format!("{}::{}:{}", sym.kind, sym.name, sym.line.max(idx as u64)),
            name: sym.name.clone(),
            kind: sym.kind.to_owned(),
            line: sym.line,
            col: 1,
            children: Vec::new(),
        })
        .collect();
    let mut state = OutlineState::default();
    state.apply_local_symbols(1, local_nodes);
    if let Some(bridge) = context.lsp_bridge {
        let intel = bridge.intel();
        state.filter_query.clone_from(&intel.outline_filter);
        state.collapsed_ids.clone_from(&intel.outline_collapsed);
        if !intel.document_symbols.is_empty() {
            let lsp_nodes = convert_lsp_symbols(&intel.document_symbols, "lsp");
            state.apply_lsp_symbols(intel.symbols_doc_rev.max(1), lsp_nodes);
        }
    }
    let rows = state.flatten_visible(Some(context.view.cursor_line));
    let visible_rows = context.view.pane_heights.side_panel_visible_rows(
        context.view.pane_heights.outline_px,
        context.viewport.height.0,
        context.drawer,
        context.diff_toolbar,
        OUTLINE_HEADER_OVERHEAD_PX,
        TREE_ROW,
    );
    let vp = ListViewport::new(
        context.shell.w6.scroll.outline,
        visible_rows,
        2,
        context.view.outline_total,
    );
    let has_scroll = vp.scrollbar_thumb(visible_rows as f32 * TREE_ROW).is_some();
    let dock_width = context.w10.map_or(OUTLINE_RIGHT_DOCK_W_PX, |w10| {
        let vis = crate::workbench_app::shell_state::SideDockVisibility {
            left: context.left_visible,
            right: context.right_visible,
        };
        w10.layout_prefs
            .effective_right_width(context.viewport.width.0, vis)
            .max(180.0)
    });

    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.container(node.child(2), context.styles.shell.frame.fit_row, |writer| {
            writer.text_static(
                node.child(2).child(1),
                context.styles.text.dim,
                state.source.badge(),
            );
            spacer(writer, context, node.child(2).child(2));
            let count = format!("{}", context.view.outline_total);
            writer.text_styled(node.child(2).child(3), context.styles.text.dim, &count);
        });
        if rows.is_empty() {
            writer.text_styled(node.child(1), context.styles.text.dim, &tr("explorer-outline-empty"));
        }
        for (slot, symbol) in rows.iter().enumerate() {
            emit_outline_row(writer, context, node.child(10 + slot as u64), symbol, dock_width);
        }
        if has_scroll {
            writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
            writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
            writer.end();
            writer.end();
        }
    });
}

fn emit_outline_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    symbol: &FlatOutlineRow,
    dock_width: f32,
) {
    let (kind_label, name_label, line_label) = format_outline_row_dynamic(
        &symbol.kind,
        &symbol.name,
        symbol.line,
        symbol.depth,
        dock_width,
    );
    let row_style = if symbol.active_cursor {
        context.styles.shell.dock.tree_row_selected
    } else {
        context.styles.shell.dock.tree_row
    };
    writer.begin_container(row, row_style);
    if !context.view.active_path.is_empty() {
        writer.on_click(context.routes.open_location.bind(context.intern_location(
            &context.view.active_path,
            symbol.line,
            symbol.col,
        )));
    }
    if symbol.has_children {
        let chevron = if symbol.collapsed {
            KodeIcon::ChevronRight
        } else {
            KodeIcon::ChevronDown
        };
        writer.icon_source(row.child(5), chevron.source(), context.styles.text.dim);
    }
    writer.icon_source(
        row.child(6),
        symbol_kind_icon(&symbol.kind).source(),
        context.styles.syntax.function,
    );
    writer.text_styled(row.child(1), context.styles.syntax.function, &kind_label);
    let name_style = if symbol.active_cursor {
        context.styles.text.accent
    } else {
        context.styles.text.body
    };
    writer.text_styled(row.child(2), name_style, &name_label);
    spacer(writer, context, row.child(3));
    writer.text_styled(row.child(4), context.styles.text.dim, &line_label);
    writer.end();
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests;
