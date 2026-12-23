// @author kongweiguang

//! Stable workbench node identities and declarative region emission.

use kpui::prelude::SlotWriter;
use kpui::types::NodeKey;

use super::chrome::{DEFAULT_STATUS_ITEMS, FixtureStyles, TextTone};

pub(super) const EDITOR_LINES: [(&str, TextTone); 6] = [
    ("fn main() -> ExitCode {", TextTone::Accent),
    (
        "    let settings = WorkbenchSettings::new()",
        TextTone::Normal,
    ),
    ("        .with_font_size_px(14.0)", TextTone::Muted),
    ("        .with_tab_spaces(4);", TextTone::Muted),
    ("    ExitCode::SUCCESS", TextTone::Keyword),
    ("}", TextTone::Accent),
];

const EDITOR_KEYS: [NodeKey; 6] = [
    NodeKey::from_str("fixture/editor/line/1"),
    NodeKey::from_str("fixture/editor/line/2"),
    NodeKey::from_str("fixture/editor/line/3"),
    NodeKey::from_str("fixture/editor/line/4"),
    NodeKey::from_str("fixture/editor/line/5"),
    NodeKey::from_str("fixture/editor/line/6"),
];

const STATUS_KEYS: [NodeKey; 4] = [
    NodeKey::from_str("fixture/status/branch"),
    NodeKey::from_str("fixture/status/changes"),
    NodeKey::from_str("fixture/status/cursor"),
    NodeKey::from_str("fixture/status/encoding"),
];

/// Emits the workbench shell and leaves each product region independently replaceable.
pub(super) fn emit_workbench(writer: &mut SlotWriter, styles: FixtureStyles) {
    writer.container(key("fixture/root"), styles.root, |writer| {
        emit_titlebar(writer, styles);
        writer.container(key("fixture/body"), styles.body, |writer| {
            emit_activity(writer, styles);
            emit_explorer(writer, styles);
            emit_editor(writer, styles);
        });
        emit_statusbar(writer, styles);
    });
}

/// Gives every sibling a compile-time semantic identity for stable reconciliation.
const fn key(value: &'static str) -> NodeKey {
    NodeKey::from_str(value)
}

/// Emits the title and quick-open entry in the fixed-height workbench titlebar.
fn emit_titlebar(writer: &mut SlotWriter, styles: FixtureStyles) {
    writer.container(key("fixture/titlebar"), styles.titlebar, |writer| {
        writer.text_static(key("fixture/titlebar/brand"), styles.title, "kode");
        writer.text_static(
            key("fixture/titlebar/project"),
            styles.title_detail,
            "Project / File",
        );
        writer.text_static(
            key("fixture/titlebar/quick-open"),
            styles.title_detail,
            "Quick Open",
        );
    });
}

/// Emits compact file, search, and source navigation labels in the 44-pixel activity rail.
fn emit_activity(writer: &mut SlotWriter, styles: FixtureStyles) {
    writer.container(key("fixture/activity"), styles.activity, |writer| {
        writer.text_static(key("fixture/activity/files"), styles.activity_item, "EX");
        writer.text_static(key("fixture/activity/search"), styles.activity_item, "SR");
        writer.text_static(key("fixture/activity/source"), styles.activity_item, "GIT");
    });
}

/// Emits the explorer stub as a provider-sized region for WP-27 to replace with real rows.
fn emit_explorer(writer: &mut SlotWriter, styles: FixtureStyles) {
    writer.container(key("fixture/explorer"), styles.explorer, |writer| {
        writer.text_static(
            key("fixture/explorer/heading"),
            styles.explorer_heading,
            "EXPLORER",
        );
        writer.text_static(
            key("fixture/explorer/project"),
            styles.explorer_item,
            "kode",
        );
        writer.text_static(key("fixture/explorer/src"), styles.explorer_item, "  src");
        writer.text_static(
            key("fixture/explorer/main"),
            styles.explorer_item,
            "    main.rs",
        );
        writer.text_static(
            key("fixture/explorer/buffer"),
            styles.explorer_item,
            "    buffer.rs",
        );
    });
}

/// Emits editor tabs, individually shaped source lines, and the terminal panel insertion point.
fn emit_editor(writer: &mut SlotWriter, styles: FixtureStyles) {
    writer.container(key("fixture/editor"), styles.editor, |writer| {
        writer.container(key("fixture/editor/tabs"), styles.tabbar, |writer| {
            writer.text_static(key("fixture/editor/tab/main"), styles.tab_active, "main.rs");
            writer.text_static(
                key("fixture/editor/tab/buffer"),
                styles.tab_inactive,
                "buffer.rs",
            );
        });
        writer.container(
            key("fixture/editor/surface"),
            styles.editor_surface,
            |writer| {
                for (index, (line, tone)) in EDITOR_LINES.iter().enumerate() {
                    let style = match tone {
                        TextTone::Normal => styles.code_normal,
                        TextTone::Muted => styles.code_muted,
                        TextTone::Accent => styles.code_accent,
                        TextTone::Keyword => styles.code_keyword,
                    };
                    if let Some(node_key) = EDITOR_KEYS.get(index) {
                        writer.text_static(*node_key, style, line);
                    }
                }
            },
        );
        emit_bottom_panel(writer, styles);
    });
}

/// Emits the visible Terminal, Problems, and Output tabs without adding diagnostic counters.
fn emit_bottom_panel(writer: &mut SlotWriter, styles: FixtureStyles) {
    writer.container(
        key("fixture/editor/bottom"),
        styles.bottom_panel,
        |writer| {
            writer.container(
                key("fixture/editor/bottom/tabs"),
                styles.panel_tabs,
                |writer| {
                    writer.text_static(
                        key("fixture/panel/terminal"),
                        styles.panel_label,
                        "Terminal",
                    );
                    writer.text_static(
                        key("fixture/panel/problems"),
                        styles.panel_label,
                        "Problems",
                    );
                    writer.text_static(key("fixture/panel/output"), styles.panel_label, "Output");
                },
            );
            writer.text_static(
                key("fixture/editor/bottom/terminal-empty"),
                styles.panel_label,
                "Terminal session ready",
            );
        },
    );
}

/// Emits only branch, change count, cursor position, and source encoding in the default statusbar.
fn emit_statusbar(writer: &mut SlotWriter, styles: FixtureStyles) {
    writer.container(key("fixture/statusbar"), styles.statusbar, |writer| {
        for (node_key, item) in STATUS_KEYS.iter().zip(DEFAULT_STATUS_ITEMS.iter()).take(2) {
            writer.text_static(*node_key, styles.status_item, item);
        }
        writer.begin_container(key("fixture/status/spacer"), styles.status_spacer);
        writer.end();
        for (node_key, item) in STATUS_KEYS.iter().zip(DEFAULT_STATUS_ITEMS.iter()).skip(2) {
            writer.text_static(*node_key, styles.status_item, item);
        }
    });
}
