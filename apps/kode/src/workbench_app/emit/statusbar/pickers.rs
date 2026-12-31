// @author kongweiguang
#![deny(unsafe_code)]

//! Statusbar picker state and anchored bottom-right emitters for font size, encoding, EOL,
//! indent, language, LSP status, and visibility toggles.

use kpui::kit::Anchored;
use kpui::prelude::{NodeKey, SemanticRole, SlotWriter};

mod layout;
#[cfg(test)]
pub(crate) use layout::{
    EOL_FOOTER_HINT, EOL_FOOTER_HINT_ZH, PICKER_MARGIN_RIGHT_PX, compute_picker_card_width,
    compute_picker_origin, estimated_picker_text_width,
};
pub(crate) use layout::{
    ENCODING_REOPEN_HINT, ENCODING_SAVE_HINT, EOL_FOOTER_PAD_X_PX, PICKER_CARD_CHROME_X_PX,
    PICKER_CARD_PAD_X_PX, PICKER_DEFAULT_CARD_W_PX, compute_picker_origin_for_font,
    picker_menu_a11y_label,
};

use super::actions::StatusbarMsg;
use super::language_picker::{LANGUAGE_ROW_GAP_PX, emit_language_picker};
pub(crate) use super::language_picker::{LANGUAGE_PICKER_VISIBLE_ROWS, language_options};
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

/// Supported line-ending choices surfaced by the EOL picker and status notices.
pub(crate) const EOL_OPTIONS: [&str; 2] = ["LF", "CRLF"];

/// Descriptive row labels shown inside the anchored EOL picker popover.
pub(crate) const EOL_DISPLAY_LABELS: [&str; 2] = ["LF (Unix)", "CRLF (Windows)"];

/// Supported indentation choices surfaced by the Indent picker `(label, width, use_tabs)`.
pub(crate) const INDENT_OPTIONS: [(&str, u8, bool); 6] = [
    ("Spaces: 2", 2, false),
    ("Spaces: 4", 4, false),
    ("Spaces: 8", 8, false),
    ("Tabs: 2", 2, true),
    ("Tabs: 4", 4, true),
    ("Tabs: 8", 8, true),
];

use crate::workbench_app::chrome::tokens::STATUS_PICKER_ROW_H_PX as PICKER_ROW_HEIGHT_PX;

/// Active action mode inside the Encoding statusbar picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum EncodingPickerMode {
    #[default]
    Reopen,
    Save,
}

/// UI summary projected for the active document's E0-003 external modification banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExternalConflictBannerState {
    pub(crate) display_name: String,
    pub(crate) disk_bytes: usize,
    pub(crate) local_bytes: usize,
    pub(crate) byte_delta: i64,
}

/// State for the E0-009 second-stage permanent delete confirmation modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PermanentDeleteConfirmState {
    pub(crate) path: String,
    pub(crate) is_dir: bool,
    /// Workspace generation captured when the trash attempt escalated; prevents cross-workspace deletion.
    pub(crate) expected_gen: u64,
    /// Kept `true` by default so accidental Enter favors Cancel over irreversible deletion.
    pub(crate) focused_cancel: bool,
}

/// Mutable transient state for statusbar pickers, encoding guards, and DD-08 safety banners.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatusbarPickerState {
    pub(crate) open: Option<StatusbarPickerKind>,
    pub(crate) language_scroll: usize,
    /// Explicit indent-mode override selected from the statusbar picker (`None` auto-detects).
    pub(crate) indent_use_tabs: Option<bool>,
    pub(crate) encoding_mode: EncodingPickerMode,
    pub(crate) encoding_dirty_confirm: bool,
    pub(crate) encoding_lossy_warning: bool,
    pub(crate) pending_reopen_encoding: Option<u8>,
    pub(crate) pending_lossy_encoding: Option<u8>,
    pub(crate) pending_font_rebuild: bool,
    pub(crate) conflict_banner: Option<ExternalConflictBannerState>,
    pub(crate) permanent_delete_confirm: Option<PermanentDeleteConfirmState>,
}

impl StatusbarPickerState {
    /// Returns a compact hash covering every visible picker field so `REGION_OVERLAY`
    /// invalidates when switching pickers, scrolling languages, or toggling guards.
    #[must_use]
    pub(crate) fn impact_hash(&self) -> u64 {
        let mut h = self.open.map_or(0_u64, |k| 1 + k as u64);
        match self.open {
            Some(StatusbarPickerKind::Language) => {
                h = h.rotate_left(7) ^ (self.language_scroll as u64);
            }
            Some(StatusbarPickerKind::Indent) => {
                h = h.rotate_left(3) ^ match self.indent_use_tabs {
                    None => 0,
                    Some(false) => 1,
                    Some(true) => 2,
                };
            }
            Some(StatusbarPickerKind::Encoding) => {
                h = h.rotate_left(3) ^ u64::from(self.encoding_mode == EncodingPickerMode::Save);
                h = h.rotate_left(1) ^ u64::from(self.encoding_dirty_confirm);
                h = h.rotate_left(1) ^ u64::from(self.encoding_lossy_warning);
                h = h.rotate_left(5) ^ self.pending_reopen_encoding.map_or(0, |v| 1 + u64::from(v));
                h = h.rotate_left(5) ^ self.pending_lossy_encoding.map_or(0, |v| 1 + u64::from(v));
            }
            _ => {}
        }
        h = h.rotate_left(1) ^ u64::from(self.conflict_banner.is_some());
        h = h.rotate_left(1) ^ u64::from(self.permanent_delete_confirm.is_some());
        h
    }

    /// Toggles the requested picker, closing it when already open.
    pub(crate) fn toggle(&mut self, kind: StatusbarPickerKind) {
        if self.open == Some(kind) {
            self.close();
        } else {
            self.open = Some(kind);
            self.language_scroll = 0;
            self.clear_encoding_confirm();
        }
    }

    /// Closes any active statusbar picker and resets transient encoding confirmations.
    pub(crate) fn close(&mut self) {
        self.open = None;
        self.language_scroll = 0;
        self.clear_encoding_confirm();
    }

    /// Clears pending dirty-reopen and lossy-save warnings without dismissing safety modals.
    pub(crate) fn clear_encoding_confirm(&mut self) {
        self.encoding_dirty_confirm = false;
        self.encoding_lossy_warning = false;
        self.pending_reopen_encoding = None;
        self.pending_lossy_encoding = None;
    }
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
    let (x, y, card_w, _est_h) = compute_picker_origin_for_font(
        context.viewport.width.0,
        context.viewport.height.0,
        kind,
        state,
        styles.meta_px,
    );
    let sb = &context.routes.statusbar;

    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    crate::workbench_app::emit::overlays::mark_scrim_a11y(writer);
    writer.on_click(sb.bind(StatusbarMsg::ClosePicker.encode()));
    writer.begin_container(root, styles.picker_card);
    writer.on_click(sb.bind(StatusbarMsg::Noop.encode()));
    // Explicitly expose Menu so UIA does not collapse descendant rows into one composite Button.
    writer.a11y(SemanticRole::Menu, picker_menu_a11y_label(kind));
    Anchored::apply_fixed_width(writer, x, y, card_w);
    match kind {
        StatusbarPickerKind::CodeFontSize => emit_font_size_picker(writer, context, styles, root),
        StatusbarPickerKind::Eol => emit_eol_picker(writer, context, styles, root),
        StatusbarPickerKind::Encoding => emit_encoding_picker(writer, context, styles, state, root),
        StatusbarPickerKind::Indent => emit_indent_picker(writer, context, styles, root),
        StatusbarPickerKind::Language => {
            emit_language_picker(writer, context, styles, state, root, card_w);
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

/// Emits clickable line-ending options (`LF (Unix)`, `CRLF (Windows)`) with active checkmark.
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
        let display = EOL_DISPLAY_LABELS.get(idx).copied().unwrap_or(option);
        let label = format!("{mark} {display}");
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
    // Converts in-memory buffer line endings; `4px` spacer + `4px` topbar_group gap aligns at `8px`.
    let footer_hint = tr("statusbar-eol-footer-hint");
    writer.begin_container(root.child(91), context.styles.shell.frame.topbar_group);
    writer.begin_container(root.child(92), context.styles.shell.frame.fit_row);
    if let Ok(over) = kpui::prelude::LayoutOverride::new_checked(
        (EOL_FOOTER_PAD_X_PX - 4.0).max(0.0),
        1.0,
        0.0,
        0.0,
        kpui::prelude::LayoutOverrideFlags::FIXED_W,
    ) {
        writer.set_layout_override(over);
    }
    writer.end();
    writer.text_styled(root.child(90), styles.text_dim, &footer_hint);
    writer.end();
}

/// Emits split Reopen-with-Encoding and Save-with-Encoding actions with safety warnings.
fn emit_encoding_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    state: &StatusbarPickerState,
    root: NodeKey,
) {
    let sb = &context.routes.statusbar;
    let reopen_mark = if state.encoding_mode == EncodingPickerMode::Reopen {
        "●"
    } else {
        "○"
    };
    let save_mark = if state.encoding_mode == EncodingPickerMode::Save {
        "●"
    } else {
        "○"
    };
    emit_action_row(
        writer,
        styles,
        root.child(90),
        &format!("{reopen_mark} Reopen with Encoding"),
        sb.bind(StatusbarMsg::SetEncodingMode(EncodingPickerMode::Reopen).encode()),
    );
    emit_action_row(
        writer,
        styles,
        root.child(91),
        &format!("{save_mark} Save with Encoding"),
        sb.bind(StatusbarMsg::SetEncodingMode(EncodingPickerMode::Save).encode()),
    );
    if state.encoding_lossy_warning {
        let warning = tr("statusbar-encoding-lossy-warning");
        writer.text_styled(root.child(100), styles.text_tnum_warn, &warning);
        emit_action_row(
            writer,
            styles,
            root.child(103),
            "Save Anyway (Lossy)",
            sb.bind(StatusbarMsg::ConfirmLossySaveEncoding.encode()),
        );
        emit_action_row(
            writer,
            styles,
            root.child(104),
            &tr("common-cancel"),
            sb.bind(StatusbarMsg::CancelEncodingConfirm.encode()),
        );
    } else if state.encoding_dirty_confirm {
        let confirm = tr("statusbar-encoding-dirty-confirm");
        writer.text_styled(root.child(101), styles.text_tnum_warn, &confirm);
        emit_action_row(
            writer,
            styles,
            root.child(105),
            "Discard & Reopen",
            sb.bind(StatusbarMsg::ConfirmReopenDirtyEncoding.encode()),
        );
        emit_action_row(
            writer,
            styles,
            root.child(106),
            &tr("common-cancel"),
            sb.bind(StatusbarMsg::CancelEncodingConfirm.encode()),
        );
    }
    for (idx, option) in ENCODING_OPTIONS.iter().enumerate() {
        let mark = if context.view.encoding.eq_ignore_ascii_case(option) {
            "✓"
        } else {
            " "
        };
        let label = format!("{mark} {option}");
        let msg = match state.encoding_mode {
            EncodingPickerMode::Reopen => StatusbarMsg::ReopenWithEncoding(idx as u8),
            EncodingPickerMode::Save => StatusbarMsg::SaveWithEncoding(idx as u8),
        };
        emit_action_row(writer, styles, root.child(1 + idx as u64), &label, sb.bind(msg.encode()));
    }
    let hint = match state.encoding_mode {
        EncodingPickerMode::Reopen => ENCODING_REOPEN_HINT,
        EncodingPickerMode::Save => ENCODING_SAVE_HINT,
    };
    writer.text_styled(root.child(102), styles.text_dim, hint);
}

/// Emits indentation width and spaces/tabs presets wired to `SetIndent` with active checkmark.
fn emit_indent_picker(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    styles: &StatusbarStyles,
    root: NodeKey,
) {
    let active_use_tabs = context.shell.statusbar_picker.indent_use_tabs.unwrap_or(false);
    for (idx, &(label, size, use_tabs)) in INDENT_OPTIONS.iter().enumerate() {
        let mark = if context.shell.settings.tab_size == size && active_use_tabs == use_tabs {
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
                .bind(StatusbarMsg::SetIndent { size, use_tabs }.encode()),
        );
    }
}

/// Emits one clickable `tnum` menu item row inside the statusbar picker card.
fn emit_action_row(
    writer: &mut SlotWriter,
    styles: &StatusbarStyles,
    row: NodeKey,
    label: &str,
    action: kpui::prelude::BoundAction,
) {
    let a11y_label = label.trim_start_matches(['✓', '●', '○', ' ']);
    writer.begin_container(row, styles.picker_row);
    writer.on_click(action);
    writer.a11y(SemanticRole::MenuItem, a11y_label);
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
        writer.a11y(SemanticRole::MenuItem, item.label());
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
