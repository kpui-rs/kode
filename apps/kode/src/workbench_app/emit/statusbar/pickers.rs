// @author kongweiguang
#![deny(unsafe_code)]

//! Statusbar picker state and anchored bottom-right emitters for font size, encoding, EOL,
//! indent, language, LSP status, and visibility toggles.

use kpui::kit::Anchored;
use kpui::prelude::{NodeKey, SlotWriter};

use super::actions::StatusbarMsg;
use super::styles::StatusbarStyles;
use crate::workbench_app::emit::common::{RenderContext, key};
use crate::workbench_app::i18n::tr;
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

/// Common syntax language options surfaced by the Language picker.
pub(crate) const LANGUAGE_OPTIONS: [&str; 9] = [
    "Plain Text",
    "Rust",
    "TOML",
    "Markdown",
    "JSON",
    "YAML",
    "HLSL",
    "TypeScript",
    "Python",
];

/// Supported indentation choices surfaced by the Indent picker.
pub(crate) const INDENT_OPTIONS: [(&str, u8); 3] =
    [("Spaces: 2", 2), ("Spaces: 4", 4), ("Spaces: 8", 8)];

use crate::workbench_app::chrome::tokens::{
    STATUS_PICKER_CARD_W_PX as PICKER_CARD_WIDTH_PX, STATUS_PICKER_ROW_H_PX as PICKER_ROW_HEIGHT_PX,
};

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

/// Estimates popover height so it anchors flush above the `26px` statusbar without clipping.
fn estimate_picker_height(kind: StatusbarPickerKind, state: &StatusbarPickerState) -> f32 {
    let rows = match kind {
        StatusbarPickerKind::CodeFontSize => {
            usize::from(MAX_CODE_FONT_SIZE_PX.saturating_sub(MIN_CODE_FONT_SIZE_PX)) + 1
        }
        // One extra row reserves space for the byte-impact note under the options.
        StatusbarPickerKind::Eol => EOL_OPTIONS.len() + 1,
        StatusbarPickerKind::Encoding => {
            ENCODING_OPTIONS.len()
                + 1
                + usize::from(state.encoding_dirty_confirm || state.encoding_lossy_warning)
        }
        StatusbarPickerKind::Indent => INDENT_OPTIONS.len(),
        StatusbarPickerKind::Language => LANGUAGE_OPTIONS.len(),
        StatusbarPickerKind::LspStatus => 2,
        StatusbarPickerKind::VisibilityMenu => StatusItemId::ALL.len() + 1,
    };
    rows as f32 * PICKER_ROW_HEIGHT_PX + 16.0
}

/// Emits the active statusbar picker wrapped in a dismissible scrim anchored above the statusbar.
pub(crate) fn emit_open_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    state: &StatusbarPickerState,
) {
    let Some(kind) = state.open else {
        return;
    };
    let scrim = key("kode/statusbar/picker/scrim");
    let root = key("kode/statusbar/picker");
    let est_h = estimate_picker_height(kind, state);
    let x = (context.viewport.width.0 - PICKER_CARD_WIDTH_PX - 12.0).max(8.0);
    let y = (context.viewport.height.0 - 26.0 - 6.0 - est_h).max(8.0);
    let sb = &context.routes.statusbar;

    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    writer.on_click(sb.bind(StatusbarMsg::ClosePicker.encode()));
    writer.begin_container(root, styles.picker_card);
    writer.on_click(sb.bind(StatusbarMsg::Noop.encode()));
    Anchored::apply_offset(writer, x, y);
    match kind {
        StatusbarPickerKind::CodeFontSize => emit_font_size_picker(writer, context, styles, root),
        StatusbarPickerKind::Eol => emit_eol_picker(writer, context, styles, root),
        StatusbarPickerKind::Encoding => emit_encoding_picker(writer, context, styles, state, root),
        StatusbarPickerKind::Indent => emit_indent_picker(writer, context, styles, root),
        StatusbarPickerKind::Language => emit_language_picker(writer, context, styles, root),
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
    writer.end();
}

/// Emits the full `12..=24` px code font size list showing proportional integer line heights.
fn emit_font_size_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: NodeKey,
) {
    for (idx, size) in (MIN_CODE_FONT_SIZE_PX..=MAX_CODE_FONT_SIZE_PX).enumerate() {
        let lh = code_font_line_height_px(size);
        let mark = if context.shell.settings.font_size == size {
            "✓"
        } else {
            " "
        };
        let label = format!("{mark} {size}px / {lh}px");
        emit_action_row(
            writer,
            styles,
            root.child(1 + idx as u64),
            &label,
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::SetFontSize(size).encode()),
        );
    }
}

/// Emits clickable line-ending options (`LF`, `CRLF`) with active checkmark.
fn emit_eol_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: NodeKey,
) {
    for (idx, option) in EOL_OPTIONS.iter().enumerate() {
        let mark = if context.view.eol.eq_ignore_ascii_case(option) {
            "✓"
        } else {
            " "
        };
        let label = format!("{mark} {option}");
        emit_action_row(
            writer,
            styles,
            root.child(1 + idx as u64),
            &label,
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::SetEol(idx as u8).encode()),
        );
    }
    // Rewrites file bytes: state the impact so the user knows this is not a view-only toggle.
    writer.text_styled(
        root.child(90),
        styles.text_dim,
        "Rewrites line endings in the file on disk",
    );
}

/// Emits clickable encoding options with active checkmark and safety warnings.
fn emit_encoding_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    state: &StatusbarPickerState,
    root: NodeKey,
) {
    if state.encoding_lossy_warning {
        let warning = tr("statusbar-encoding-lossy-warning");
        writer.text_styled(root.child(100), styles.text_tnum_warn, &warning);
    } else if state.encoding_dirty_confirm {
        let confirm = tr("statusbar-encoding-dirty-confirm");
        writer.text_styled(root.child(101), styles.text_tnum_warn, &confirm);
    }
    for (idx, option) in ENCODING_OPTIONS.iter().enumerate() {
        let mark = if context.view.encoding.eq_ignore_ascii_case(option) {
            "✓"
        } else {
            " "
        };
        let label = format!("{mark} {option}");
        emit_action_row(
            writer,
            styles,
            root.child(1 + idx as u64),
            &label,
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::SetEncoding(idx as u8).encode()),
        );
    }
    // Re-encoding rewrites file bytes on save; surface the impact plainly in the picker.
    writer.text_styled(
        root.child(102),
        styles.text_dim,
        "Re-encodes the file bytes when saved",
    );
}

/// Emits clickable syntax language choices with active checkmark.
fn emit_language_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: NodeKey,
) {
    for (idx, option) in LANGUAGE_OPTIONS.iter().enumerate() {
        let mark = if context.view.language.eq_ignore_ascii_case(option) {
            "✓"
        } else {
            " "
        };
        let shown = crate::workbench_app::i18n::display_language_name(option);
        let label = format!("{mark} {shown}");
        emit_action_row(
            writer,
            styles,
            root.child(1 + idx as u64),
            &label,
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::SetLanguage(idx as u8).encode()),
        );
    }
}

/// Emits indentation width presets wired to `SetTabSize` with active checkmark.
fn emit_indent_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: NodeKey,
) {
    for (idx, &(label, size)) in INDENT_OPTIONS.iter().enumerate() {
        let mark = if context.shell.settings.tab_size == size {
            "✓"
        } else {
            " "
        };
        let text = format!("{mark} {label}");
        emit_action_row(
            writer,
            styles,
            root.child(1 + idx as u64),
            &text,
            context
                .routes
                .statusbar
                .bind(StatusbarMsg::SetTabSize(size).encode()),
        );
    }
}

/// Emits one clickable `tnum` row inside the statusbar picker card.
fn emit_action_row(
    writer: &mut SlotWriter,
    styles: &StatusbarStyles,
    row: NodeKey,
    label: &str,
    action: kpui::prelude::BoundAction,
) {
    writer.begin_container(row, styles.picker_row);
    writer.on_click(action);
    writer.text_styled(row.child(1), styles.text_tnum, label);
    writer.end();
}

/// Emits the right-click checkbox menu controlling `StatusbarVisibility` plus reset defaults.
fn emit_visibility_menu(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: NodeKey,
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
    let reset_label = tr("statusbar-restore-default");
    emit_action_row(
        writer,
        styles,
        root.child(99),
        &reset_label,
        context
            .routes
            .statusbar
            .bind(StatusbarMsg::ResetVisibility.encode()),
    );
}
