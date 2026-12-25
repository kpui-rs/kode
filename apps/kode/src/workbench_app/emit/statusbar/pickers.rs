// @author kongweiguang
#![deny(unsafe_code)]

//! Statusbar picker state and emitters for font size, encoding, EOL, indent, language, and visibility.

use kpui::prelude::SlotWriter;

use super::actions::StatusbarMsg;
use super::styles::StatusbarStyles;
use crate::workbench_app::emit::common::{RenderContext, key};
use crate::workbench_app::shell_state::{
    MAX_CODE_FONT_SIZE_PX, MIN_CODE_FONT_SIZE_PX, StatusItemId, code_font_line_height_px,
};

/// Picker popover opened from a right-side statusbar pill or right-click menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusbarPickerKind {
    CodeFontSize,
    Language,
    Encoding,
    Eol,
    Indent,
    LspStatus,
    VisibilityMenu,
}

/// Supported file encoding choices surfaced by the Encoding picker.
pub(crate) const ENCODING_OPTIONS: [&str; 6] = [
    "UTF-8",
    "UTF-16 LE",
    "UTF-16 BE",
    "GBK",
    "GB18030",
    "Shift-JIS",
];

/// Supported line-ending choices surfaced by the EOL picker.
pub(crate) const EOL_OPTIONS: [&str; 2] = ["LF", "CRLF"];

/// Supported indentation choices surfaced by the Indent picker.
pub(crate) const INDENT_OPTIONS: [(&str, u8); 3] = [
    ("Spaces: 2", 2),
    ("Spaces: 4", 4),
    ("Spaces: 8", 8),
];

/// Mutable transient state for statusbar pickers and encoding safety guards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusbarPickerState {
    pub(crate) open: Option<StatusbarPickerKind>,
    pub(crate) encoding_dirty_confirm: bool,
    pub(crate) encoding_lossy_warning: bool,
    pub(crate) pending_font_rebuild: bool,
}

impl StatusbarPickerState {
    /// Toggles the requested picker, closing it when already open.
    pub(crate) fn toggle(&mut self, kind: StatusbarPickerKind) {
        if self.open == Some(kind) {
            self.close();
        } else {
            self.open = Some(kind);
            self.encoding_dirty_confirm = false;
        }
    }

    /// Closes any active statusbar picker and resets transient confirmation guards.
    pub(crate) fn close(&mut self) {
        self.open = None;
        self.encoding_dirty_confirm = false;
    }
}

/// Emits the active statusbar picker menu when one is open.
pub(crate) fn emit_open_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    state: &StatusbarPickerState,
) {
    let Some(kind) = state.open else {
        return;
    };
    let root = key("kode/statusbar/picker");
    writer.begin_container(root, styles.picker_card);
    match kind {
        StatusbarPickerKind::CodeFontSize => emit_font_size_picker(writer, context, styles, root),
        StatusbarPickerKind::Eol => emit_static_options(writer, styles, root, &EOL_OPTIONS),
        StatusbarPickerKind::Encoding => emit_encoding_picker(writer, styles, state, root),
        StatusbarPickerKind::Indent => emit_indent_picker(writer, context, styles, root),
        StatusbarPickerKind::Language => {
            writer.text_styled(root.child(1), styles.text_muted, context.view.language);
        }
        StatusbarPickerKind::LspStatus => {
            writer.text_styled(
                root.child(1),
                styles.text_muted,
                &context.shell.settings.lsp_status_label,
            );
        }
        StatusbarPickerKind::VisibilityMenu => {
            emit_visibility_menu(writer, context, styles, root);
        }
    }
    writer.end();
}

/// Emits the full `12..=24` px code font size list showing proportional integer line heights.
fn emit_font_size_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: kpui::prelude::NodeKey,
) {
    for (idx, size) in (MIN_CODE_FONT_SIZE_PX..=MAX_CODE_FONT_SIZE_PX).enumerate() {
        let row = root.child(1 + idx as u64);
        let lh = code_font_line_height_px(size);
        let mark = if context.shell.settings.font_size == size {
            "✓"
        } else {
            " "
        };
        let label = format!("{mark} {size}px / {lh}px");
        writer.begin_container(row, styles.picker_row);
        writer.on_click(
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::SetFontSize(size).encode()),
        );
        writer.text_styled(row.child(1), styles.text_tnum, &label);
        writer.end();
    }
}

/// Emits static EOL labels.
fn emit_static_options(
    writer: &mut SlotWriter,
    styles: &StatusbarStyles,
    root: kpui::prelude::NodeKey,
    options: &[&str],
) {
    for (idx, option) in options.iter().enumerate() {
        let row = root.child(1 + idx as u64);
        writer.begin_container(row, styles.picker_row);
        writer.text_styled(row.child(1), styles.text_tnum, option);
        writer.end();
    }
}

/// Emits encoding options with explicit safety warnings for dirty or undecodable buffers.
fn emit_encoding_picker(
    writer: &mut SlotWriter,
    styles: &StatusbarStyles,
    state: &StatusbarPickerState,
    root: kpui::prelude::NodeKey,
) {
    if state.encoding_lossy_warning {
        writer.text_styled(
            root.child(100),
            styles.text_tnum_warn,
            "只读预览，禁直接覆盖保存",
        );
    } else if state.encoding_dirty_confirm {
        writer.text_styled(root.child(101), styles.text_tnum_warn, "存在未保存更改，请先确认");
    }
    emit_static_options(writer, styles, root, &ENCODING_OPTIONS);
}

/// Emits indentation width presets wired to `SetTabSize`.
fn emit_indent_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: kpui::prelude::NodeKey,
) {
    for (idx, &(label, size)) in INDENT_OPTIONS.iter().enumerate() {
        let row = root.child(1 + idx as u64);
        writer.begin_container(row, styles.picker_row);
        writer.on_click(
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::SetTabSize(size).encode()),
        );
        writer.text_styled(row.child(1), styles.text_tnum, label);
        writer.end();
    }
}

/// Emits the right-click checkbox menu controlling `StatusbarVisibility` plus reset defaults.
fn emit_visibility_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: kpui::prelude::NodeKey,
) {
    let vis = context.shell.settings.statusbar_visibility;
    for (idx, item) in StatusItemId::ALL.into_iter().enumerate() {
        let row = root.child(1 + idx as u64);
        let mark = if vis.is_visible(item) { "✓" } else { " " };
        let label = format!("{mark} {}", item.label());
        writer.begin_container(row, styles.picker_row);
        if item.is_hideable() {
            writer.on_click(
                context
                    .routes
                    .statusbar
                    .bind(StatusbarMsg::ToggleVisibility(item).encode()),
            );
        }
        writer.text_styled(
            row.child(1),
            if item.is_hideable() {
                styles.text_tnum
            } else {
                styles.text_tnum_dim
            },
            &label,
        );
        writer.end();
    }
    let reset = root.child(99);
    writer.begin_container(reset, styles.picker_row);
    writer.on_click(
        context
            .routes
            .statusbar
            .bind(StatusbarMsg::ResetVisibility.encode()),
    );
    writer.text_styled(reset.child(1), styles.text_tnum_accent, "恢复默认");
    writer.end();
}
