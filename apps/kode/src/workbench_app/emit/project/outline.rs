// @author kongweiguang
#![deny(unsafe_code)]

//! Dual-source LSP+AST Outline emitter (`Alt+7` `288px` Right Dock / collapsible Project Bottom).

mod model;

pub(crate) use self::model::{matches_initialism_fuzzy, outline_ui_signature};
#[cfg(test)]
pub(crate) use self::model::{
    OUTLINE_PROJECT_BOTTOM_MIN_H_PX, OutlineSourceKind,
};
use self::model::{
    FlatOutlineRow, OUTLINE_ICON_PX, OUTLINE_RIGHT_DOCK_W_PX, OutlineNode, OutlineState,
};

use kpui::prelude::{NodeKey, SemanticRole, SlotWriter, StyleId};
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use super::super::common::{RenderContext, key, spacer};
use crate::icons::KodeIcon;
use crate::theme::metrics::{TREE_INDENT, TREE_ROW};
use crate::workbench_app::i18n::tr;
use crate::workbench_app::shell_state::ListViewport;

use crate::workbench_app::chrome::tokens::OUTLINE_HEADER_OVERHEAD_PX;
use crate::workbench_app::emit::statusbar::actions::{
    StatusbarMsg, breadcrumbs_outline as outline_actions,
};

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
        b"struct" | b"class" | b"interface" | b"iface" | b"trait" => KodeIcon::Tag,
        b"enum" | b"type" | b"const" => KodeIcon::Outline,
        b"impl" => KodeIcon::Sliders,
        b"mod" => KodeIcon::Folder,
        _ => KodeIcon::File,
    }
}

/// Maps a symbol kind label to a theme-aware syntax style for Dark and Light contrast.
#[must_use]
pub(crate) const fn symbol_kind_style(context: &RenderContext<'_>, kind: &str) -> StyleId {
    match kind.as_bytes() {
        b"fn" | b"method" => context.styles.syntax.function,
        b"struct" | b"class" => context.styles.syntax.type_,
        b"enum" | b"type" => context.styles.syntax.tag,
        b"trait" | b"interface" | b"iface" => context.styles.syntax.keyword,
        b"impl" => context.styles.text.muted,
        b"mod" => context.styles.syntax.string,
        b"const" => context.styles.syntax.number,
        _ => context.styles.text.dim,
    }
}

/// Converts a decoded hierarchical LSP symbol tree into persistent `OutlineNode` entries.
///
/// Uses stable symbol-path IDs without line numbers so collapsed state survives edits above the
/// symbol; duplicate sibling names are disambiguated with an ordinal suffix only when needed.
fn convert_lsp_symbols(symbols: &[kode_lsp::LspDocumentSymbol], prefix: &str) -> Vec<OutlineNode> {
    let mut name_counts: std::collections::BTreeMap<(&str, &str), usize> =
        std::collections::BTreeMap::new();
    symbols
        .iter()
        .map(|sym| {
            let entry = name_counts
                .entry((sym.kind.as_str(), sym.name.as_str()))
                .or_insert(0);
            let occ = *entry;
            *entry += 1;
            let id = if occ == 0 {
                format!("{prefix}/{}::{}", sym.kind, sym.name)
            } else {
                format!("{prefix}/{}::{}#{occ}", sym.kind, sym.name)
            };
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

/// Selects the symbol list for `Ctrl+F12` File Structure, preferring live LSP `documentSymbol`
/// over the local lexical AST fallback when available.
#[cfg(test)]
#[must_use]
pub(crate) fn select_ctrl_f12_symbols(
    lsp_symbols: &[kode_lsp::LspDocumentSymbol],
    local_symbols: &[crate::workbench_app::model::OutlineRow],
) -> (OutlineSourceKind, Vec<OutlineNode>) {
    if !lsp_symbols.is_empty() {
        return (
            OutlineSourceKind::Lsp,
            convert_lsp_symbols(lsp_symbols, "lsp"),
        );
    }
    let nodes = local_symbols
        .iter()
        .enumerate()
        .map(|(idx, sym)| OutlineNode {
            id: format!("ast/{}::{}#{idx}", sym.kind, sym.name),
            name: sym.name.clone(),
            kind: sym.kind.to_owned(),
            line: sym.line,
            col: 1,
            children: Vec::new(),
        })
        .collect();
    (OutlineSourceKind::Ast, nodes)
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
    let mut state = OutlineState {
        sort_alpha: context.shell.w6.outline_sort_alpha,
        ..OutlineState::default()
    };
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
        emit_outline_header(writer, context, node.child(2), &state, rows.len());
        if rows.is_empty() {
            writer.text_styled(node.child(1), context.styles.text.dim, &tr("explorer-outline-empty"));
        }
        let mut active_outline_hashes = Vec::new();
        for (slot, symbol) in rows.iter().enumerate() {
            emit_outline_row(
                writer,
                context,
                node.child(10 + slot as u64),
                symbol,
                dock_width,
                &mut active_outline_hashes,
            );
        }
        outline_actions::retain_outline_ids(&active_outline_hashes);
        if has_scroll {
            writer.begin_container(node.child(999), context.styles.shell.dock.scrollbar_track);
            writer.begin_container(node.child(1000), context.styles.shell.dock.scrollbar_thumb);
            writer.end();
            writer.end();
        }
    });
}

fn emit_outline_header(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    header: NodeKey,
    state: &OutlineState,
    visible_count: usize,
) {
    // Use `dock.header` so Structure matches peer tool windows with 8px right padding and 6px gaps.
    writer.container(header, context.styles.shell.dock.header, |writer| {
        writer.text_static(header.child(1), context.styles.text.dim, state.source.badge());
        if !state.filter_query.is_empty() {
            let chip = format!(" /{} x", state.filter_query);
            writer.begin_container(header.child(4), context.styles.shell.dock.tree_row);
            writer.on_click(
                context
                    .routes
                    .statusbar
                    .bind(StatusbarMsg::OutlineClearFilter.encode()),
            );
            writer.text_styled(header.child(4).child(1), context.styles.text.accent, &chip);
            writer.end();
        }
        spacer(writer, context, header.child(2));
        writer.begin_container(header.child(5), context.styles.shell.controls.header_icon_button);
        writer.a11y(SemanticRole::Button, "Expand All");
        writer.on_click(
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::OutlineExpandAll.encode()),
        );
        writer.icon_source(
            header.child(5).child(1),
            KodeIcon::ExpandAll.source(),
            context.styles.text.muted,
        );
        writer.end();
        writer.begin_container(header.child(6), context.styles.shell.controls.header_icon_button);
        writer.a11y(SemanticRole::Button, "Collapse All");
        writer.on_click(
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::OutlineCollapseAll.encode()),
        );
        writer.icon_source(
            header.child(6).child(1),
            KodeIcon::CollapseAll.source(),
            context.styles.text.muted,
        );
        writer.end();
        let sort_fg = if state.sort_alpha {
            context.styles.text.accent
        } else {
            context.styles.text.muted
        };
        writer.begin_container(header.child(7), context.styles.shell.controls.header_icon_button);
        // Widen the text toggle beyond the 22px square icon button so "A-Z" breathes before count.
        if let Ok(ov) = LayoutOverride::new_checked(
            30.0,
            22.0,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
        ) {
            writer.set_layout_override(ov);
        }
        writer.a11y(SemanticRole::ToggleButton, "Sort Alphabetically");
        writer.a11y_value(if state.sort_alpha { "checked" } else { "unchecked" });
        writer.on_click(
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::OutlineToggleSort.encode()),
        );
        writer.text_static(header.child(7).child(1), sort_fg, "A-Z");
        writer.end();
        let count = format!("{visible_count}");
        writer.text_styled(header.child(3), context.styles.text.dim, &count);
    });
}

fn emit_outline_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: NodeKey,
    symbol: &FlatOutlineRow,
    dock_width: f32,
    active_hashes: &mut Vec<u64>,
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
    if let Ok(ov) = LayoutOverride::new_checked(0.0, TREE_ROW, 0.0, 0.0, LayoutOverrideFlags::FIXED_H) {
        writer.set_layout_override(ov);
    }
    let a11y_label = format!("{} {}:{}", symbol.kind, symbol.name, symbol.line);
    writer.a11y(SemanticRole::ListItem, &a11y_label);
    if symbol.active_cursor {
        writer.a11y_value("active");
    }
    if !context.view.active_path.is_empty() {
        writer.on_click(context.routes.open_location.bind(context.intern_location(
            &context.view.active_path,
            symbol.line,
            symbol.col,
        )));
    }
    if symbol.depth > 0 {
        let indent_w = (symbol.depth as f32 * TREE_INDENT).min((dock_width * 0.4).max(TREE_INDENT));
        writer.begin_container(row.child(49), context.styles.shell.frame.fit_row);
        if let Ok(ov) = LayoutOverride::new_checked(
            indent_w,
            1.0,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
        ) {
            writer.set_layout_override(ov);
        }
        writer.end();
    }
    if symbol.has_children {
        let chevron = if symbol.collapsed {
            KodeIcon::ChevronRight
        } else {
            KodeIcon::ChevronDown
        };
        let hash = outline_actions::register_outline_id(&symbol.id);
        active_hashes.push(hash);
        writer.begin_container(row.child(50), context.styles.shell.controls.header_icon_button);
        writer.on_click(
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::OutlineToggleNode(hash).encode()),
        );
        writer.icon_source(row.child(5), chevron.source(), context.styles.text.dim);
        writer.end();
    }
    let kind_fg = if symbol.active_cursor {
        context.styles.text.accent
    } else {
        symbol_kind_style(context, &symbol.kind)
    };
    writer.icon_source(row.child(6), symbol_kind_icon(&symbol.kind).source(), kind_fg);
    writer.text_styled(row.child(1), kind_fg, &kind_label);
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
