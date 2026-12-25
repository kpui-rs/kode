// @author kongweiguang
#![deny(unsafe_code)]

//! Virtualized CSV/TSV grid and paged `Offset | 8+8 Hex | ASCII` Hex viewer emitters.

use kode_preview::HexByteInspection;
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;

/// Input bundle for emitting the virtualized CSV/TSV preview table.
pub(crate) struct CsvEmitProps<'a> {
    pub(crate) row_count: u64,
    pub(crate) row_offset: u64,
    pub(crate) headers: &'a [String],
    pub(crate) rows: &'a [Vec<String>],
    pub(crate) filter: &'a str,
}

/// Input bundle for emitting the paged Hex preview viewer.
pub(crate) struct HexEmitProps<'a> {
    pub(crate) total_bytes: u64,
    pub(crate) offset: u64,
    pub(crate) page_index: u64,
    pub(crate) total_pages: u64,
    pub(crate) lines: &'a [String],
    pub(crate) inspector: Option<&'a HexByteInspection>,
}

/// Emits a scrollable virtualized CSV/TSV window with sticky header and filter count.
pub(crate) fn emit_csv(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: &CsvEmitProps<'_>,
) {
    let summary = if props.filter.is_empty() {
        let end = props.row_offset.saturating_add(props.rows.len() as u64);
        crate::workbench_app::i18n::tr_args(
            "editor-preview-csv-summary",
            &[
                ("count", kode_core::i18n::ArgValue::Int(props.row_count as i64)),
                ("start", kode_core::i18n::ArgValue::Int(props.row_offset as i64)),
                ("end", kode_core::i18n::ArgValue::Int(end as i64)),
            ],
        )
    } else {
        crate::workbench_app::i18n::tr_args(
            "editor-preview-csv-filtered",
            &[
                ("query", kode_core::i18n::ArgValue::Str(props.filter)),
                ("count", kode_core::i18n::ArgValue::Int(props.row_count as i64)),
                ("start", kode_core::i18n::ArgValue::Int(props.row_offset as i64)),
            ],
        )
    };
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &summary);
        if !props.headers.is_empty() {
            let header_line = props.headers.join("  │  ");
            writer.text_styled(node.child(2), context.styles.text.title, &header_line);
        }
        for (idx, cells) in props.rows.iter().enumerate() {
            let line = format!(
                "{:>6}  {}",
                props.row_offset + idx as u64 + 1,
                cells.join("  │  ")
            );
            writer.text_styled(
                node.child(10 + idx as u64),
                context.styles.text.body,
                &line,
            );
        }
    });
}

/// Emits paged Hex lines (`Offset | 8+8 Hex | ASCII`), page status, and byte-order inspector.
pub(crate) fn emit_hex(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    props: &HexEmitProps<'_>,
) {
    let summary = format!(
        "Hex · {} B · offset 0x{:X} · page {}/{} (Ctrl+G jump)",
        props.total_bytes,
        props.offset,
        props.page_index + 1,
        props.total_pages
    );
    writer.container(node, context.styles.shell.dock.body, |writer| {
        writer.text_styled(node.child(1), context.styles.text.dim, &summary);
        if let Some(insp) = props.inspector {
            let insp_text = format!(
                "u8={}  i16={}  u32={}  f32={}  char={}",
                insp.u8_val,
                insp.i16_le.map_or("-".to_owned(), |v| v.to_string()),
                insp.u32_le.map_or("-".to_owned(), |v| v.to_string()),
                insp.f32_le.map_or("-".to_owned(), |v| format!("{v:.3}")),
                insp.utf8_char.map_or('.', |c| if c.is_control() { '.' } else { c }),
            );
            writer.text_styled(node.child(2), context.styles.text.muted, &insp_text);
        }
        if props.lines.is_empty() {
            let empty = crate::workbench_app::i18n::tr("editor-preview-empty-parens");
            writer.text_styled(node.child(3), context.styles.text.muted, &empty);
        }
        for (idx, line) in props.lines.iter().enumerate() {
            writer.text_styled(
                node.child(10 + idx as u64),
                context.styles.syntax.body,
                line,
            );
        }
    });
}
