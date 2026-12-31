// @author kongweiguang
#![deny(unsafe_code)]

//! Statusbar messages, lossless route encoding, and reducer handlers.

mod encoding_conflict;
pub(crate) mod breadcrumbs_outline;
pub(crate) use self::breadcrumbs_outline as dd11;

pub(crate) use self::encoding_conflict::sync_conflict_banner;

use kode_core::i18n::ArgValue;
use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Route, ValueState};

use super::pickers::{EncodingPickerMode, StatusbarPickerKind};
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::{
    ActiveInput, MAX_CODE_FONT_SIZE_PX, MIN_CODE_FONT_SIZE_PX, PanelId, StatusItemId,
    next_code_font_quick_cycle,
};

/// Compact typed actions emitted by Wave C statusbar pills, breadcrumbs, pickers, and DD-08 modals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusbarMsg {
    OpenProblems,
    FocusBreadcrumbs,
    OpenGoToLine,
    QuickCycleFontSize,
    SetFontSize(u8),
    SetTabSize(u8),
    SetIndent { size: u8, use_tabs: bool },
    SetEol(u8),
    SetEncoding(u8),
    ReopenWithEncoding(u8),
    SaveWithEncoding(u8),
    SetEncodingMode(EncodingPickerMode),
    ConfirmReopenDirtyEncoding,
    ConfirmLossySaveEncoding,
    CancelEncodingConfirm,
    ConflictCompare,
    ConflictReloadDisk,
    ConflictKeepMine,
    ConflictSaveAs,
    ConflictDismiss,
    PermanentDeleteConfirm,
    PermanentDeleteCancel,
    SetLanguage(u8),
    TogglePicker(StatusbarPickerKind),
    ClosePicker,
    ToggleVisibility(StatusItemId),
    ResetVisibility,
    BreadcrumbClick(usize),
    BreadcrumbRevealFolder(usize),
    BreadcrumbOpenSymbols,
    BreadcrumbFocusEditor,
    BreadcrumbAccept(usize),
    BreadcrumbMove(i8),
    BreadcrumbClose,
    OutlineToggleNode(u64),
    OutlineExpandAll,
    OutlineCollapseAll,
    OutlineClearFilter,
    OutlineToggleSort,
    PluginItem(usize),
    DismissNotice,
    Noop,
}

impl StatusbarMsg {
    /// Losslessly packs a statusbar message into a `u64` route payload.
    pub(crate) const fn encode(self) -> u64 {
        match self {
            Self::OpenProblems => 1,
            Self::FocusBreadcrumbs => 2,
            Self::OpenGoToLine => 3,
            Self::QuickCycleFontSize => 4,
            Self::SetFontSize(size) => 100 | ((size as u64) << 8),
            Self::SetTabSize(size) => 101 | ((size as u64) << 8),
            Self::SetIndent { size, use_tabs } => {
                121 | ((size as u64) << 8) | ((if use_tabs { 1_u64 } else { 0_u64 }) << 16)
            }
            Self::SetEol(idx) => 105 | ((idx as u64) << 8),
            Self::SetEncoding(idx) => 106 | ((idx as u64) << 8),
            Self::SetLanguage(idx) => 107 | ((idx as u64) << 8),
            Self::ConflictCompare => 108,
            Self::ConflictReloadDisk => 109,
            Self::ConflictKeepMine => 110,
            Self::ConflictSaveAs => 111,
            Self::ConflictDismiss => 112,
            Self::PermanentDeleteConfirm => 113,
            Self::PermanentDeleteCancel => 114,
            Self::ReopenWithEncoding(idx) => 115 | ((idx as u64) << 8),
            Self::SaveWithEncoding(idx) => 116 | ((idx as u64) << 8),
            Self::ConfirmReopenDirtyEncoding => 117,
            Self::ConfirmLossySaveEncoding => 118,
            Self::CancelEncodingConfirm => 119,
            Self::SetEncodingMode(mode) => {
                let code = match mode {
                    EncodingPickerMode::Reopen => 0,
                    EncodingPickerMode::Save => 1,
                };
                120 | (code << 8)
            }
            Self::TogglePicker(kind) => 102 | ((picker_code(kind) as u64) << 8),
            Self::ClosePicker => 5,
            Self::ToggleVisibility(item) => 103 | ((item as u64) << 8),
            Self::ResetVisibility => 6,
            Self::BreadcrumbClick(idx) => 104 | ((idx as u64) << 8),
            Self::BreadcrumbRevealFolder(idx) => 137 | ((idx as u64) << 8),
            Self::BreadcrumbOpenSymbols => 138,
            Self::BreadcrumbFocusEditor => 139,
            Self::BreadcrumbAccept(idx) => 130 | ((idx as u64) << 8),
            Self::BreadcrumbMove(delta) => 131 | ((if delta < 0 { 0_u64 } else { 1_u64 }) << 8),
            Self::BreadcrumbClose => 132,
            Self::OutlineToggleNode(hash) => {
                // Pack 56 high bits of the stable path hash alongside tag 133.
                133 | ((hash & 0x00ff_ffff_ffff_ffff) << 8)
            }
            Self::OutlineExpandAll => 134,
            Self::OutlineCollapseAll => 135,
            Self::OutlineClearFilter => 136,
            Self::OutlineToggleSort => 141,
            Self::PluginItem(idx) => 140 | ((idx as u64) << 8),
            Self::DismissNotice => 7,
            Self::Noop => 0,
        }
    }

    /// Decodes a `u64` route payload back into a typed `StatusbarMsg`.
    pub(crate) const fn decode(raw: u64) -> Self {
        let tag = raw & 0xff;
        let arg = raw >> 8;
        match tag {
            1 => Self::OpenProblems,
            2 => Self::FocusBreadcrumbs,
            3 => Self::OpenGoToLine,
            4 => Self::QuickCycleFontSize,
            5 => Self::ClosePicker,
            6 => Self::ResetVisibility,
            7 => Self::DismissNotice,
            100 => Self::SetFontSize(arg as u8),
            101 => Self::SetTabSize(arg as u8),
            102 => match picker_from_code(arg) {
                Some(kind) => Self::TogglePicker(kind),
                None => Self::Noop,
            },
            103 => match StatusItemId::from_raw(arg) {
                Some(item) => Self::ToggleVisibility(item),
                None => Self::Noop,
            },
            104 => Self::BreadcrumbClick(arg as usize),
            137 => Self::BreadcrumbRevealFolder(arg as usize),
            138 => Self::BreadcrumbOpenSymbols,
            139 => Self::BreadcrumbFocusEditor,
            130 => Self::BreadcrumbAccept(arg as usize),
            131 => Self::BreadcrumbMove(if arg == 0 { -1 } else { 1 }),
            132 => Self::BreadcrumbClose,
            133 => Self::OutlineToggleNode(arg),
            134 => Self::OutlineExpandAll,
            135 => Self::OutlineCollapseAll,
            136 => Self::OutlineClearFilter,
            141 => Self::OutlineToggleSort,
            140 => Self::PluginItem(arg as usize),
            105 => Self::SetEol(arg as u8),
            106 => Self::SetEncoding(arg as u8),
            107 => Self::SetLanguage(arg as u8),
            108 => Self::ConflictCompare,
            109 => Self::ConflictReloadDisk,
            110 => Self::ConflictKeepMine,
            111 => Self::ConflictSaveAs,
            112 => Self::ConflictDismiss,
            113 => Self::PermanentDeleteConfirm,
            114 => Self::PermanentDeleteCancel,
            115 => Self::ReopenWithEncoding(arg as u8),
            116 => Self::SaveWithEncoding(arg as u8),
            117 => Self::ConfirmReopenDirtyEncoding,
            118 => Self::ConfirmLossySaveEncoding,
            119 => Self::CancelEncodingConfirm,
            120 => match arg {
                0 => Self::SetEncodingMode(EncodingPickerMode::Reopen),
                1 => Self::SetEncodingMode(EncodingPickerMode::Save),
                _ => Self::Noop,
            },
            121 => Self::SetIndent {
                size: (arg & 0xff) as u8,
                use_tabs: (arg >> 8) != 0,
            },
            _ => Self::Noop,
        }
    }
}

/// Registers the single multiplexed statusbar route into `AppSetup`.
pub(crate) fn register_statusbar_route(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<Route<u64>, RegisterError> {
    setup.route(|raw| WorkbenchMsg::Statusbar(StatusbarMsg::decode(raw)))
}

/// Handles one `StatusbarMsg`, persisting JSONC preferences when modified.
pub(crate) fn reduce_statusbar(
    state: &mut WorkbenchState,
    msg: StatusbarMsg,
) -> Result<(), String> {
    match msg {
        StatusbarMsg::OpenProblems => {
            state.shell.statusbar_picker.close();
            state.shell.activate_panel(PanelId::Problems);
        }
        StatusbarMsg::FocusBreadcrumbs => {
            state.shell.statusbar_picker.close();
            state.shell.breadcrumb_dropdown.focused_index = Some(0);
        }
        StatusbarMsg::OpenGoToLine => {
            state.shell.statusbar_picker.close();
            state.shell.breadcrumb_dropdown.close();
            crate::workbench_app::messages::search_quick_open::open_quick_open(
                state,
                QuickOpenMode::GoToLine,
            );
            state.shell.active_input = ActiveInput::Editor;
        }
        StatusbarMsg::QuickCycleFontSize => {
            let next = next_code_font_quick_cycle(state.shell.settings.font_size);
            return apply_code_font_size(state, next);
        }
        StatusbarMsg::SetFontSize(size) => {
            state.shell.statusbar_picker.close();
            return apply_code_font_size(
                state,
                size.clamp(MIN_CODE_FONT_SIZE_PX, MAX_CODE_FONT_SIZE_PX),
            );
        }
        StatusbarMsg::SetTabSize(size) => return apply_indent(state, size, false),
        StatusbarMsg::SetIndent { size, use_tabs } => return apply_indent(state, size, use_tabs),
        StatusbarMsg::SetEol(idx) => encoding_conflict::apply_eol_choice(state, idx),
        StatusbarMsg::SetEncoding(idx) => encoding_conflict::apply_encoding_for_mode(state, idx),
        StatusbarMsg::ReopenWithEncoding(idx) => encoding_conflict::apply_reopen_with_encoding(state, idx),
        StatusbarMsg::SaveWithEncoding(idx) => encoding_conflict::apply_save_with_encoding(state, idx),
        StatusbarMsg::SetEncodingMode(mode) => encoding_conflict::set_encoding_mode(state, mode),
        StatusbarMsg::ConfirmReopenDirtyEncoding => encoding_conflict::confirm_reopen_dirty_encoding(state),
        StatusbarMsg::ConfirmLossySaveEncoding => encoding_conflict::confirm_lossy_save_encoding(state),
        StatusbarMsg::CancelEncodingConfirm => encoding_conflict::cancel_encoding_confirm(state),
        StatusbarMsg::ConflictCompare => encoding_conflict::handle_conflict_compare(state),
        StatusbarMsg::ConflictReloadDisk => encoding_conflict::handle_conflict_reload_disk(state),
        StatusbarMsg::ConflictKeepMine => encoding_conflict::handle_conflict_keep_mine(state),
        StatusbarMsg::ConflictSaveAs => encoding_conflict::handle_conflict_save_as(state),
        StatusbarMsg::ConflictDismiss => encoding_conflict::handle_conflict_dismiss(state),
        StatusbarMsg::PermanentDeleteConfirm => encoding_conflict::handle_permanent_delete_confirm(state),
        StatusbarMsg::PermanentDeleteCancel => encoding_conflict::handle_permanent_delete_cancel(state),
        StatusbarMsg::SetLanguage(idx) => apply_language_override(state, idx),
        StatusbarMsg::TogglePicker(kind) => {
            state.shell.breadcrumb_dropdown.close();
            state.shell.statusbar_picker.toggle(kind);
        }
        StatusbarMsg::ClosePicker => {
            state.shell.statusbar_picker.close();
            state.shell.breadcrumb_dropdown.close();
        }
        StatusbarMsg::ToggleVisibility(item) => {
            state.shell.settings.statusbar_visibility.toggle(item);
            let bits = state.shell.settings.statusbar_visibility.hidden_bits();
            return state
                .shell
                .settings
                .apply_jsonc_update("workbench.statusBar.hidden", &bits.to_string());
        }
        StatusbarMsg::ResetVisibility => {
            state.shell.settings.statusbar_visibility.reset_defaults();
            return state
                .shell
                .settings
                .apply_jsonc_update("workbench.statusBar.hidden", "0");
        }
        StatusbarMsg::PluginItem(idx) => dispatch_plugin_item(state, idx),
        StatusbarMsg::DismissNotice => state.shell.notice = None,
        StatusbarMsg::Noop => {}
        other => breadcrumbs_outline::reduce_dd11_statusbar(state, other),
    }
    Ok(())
}

fn dispatch_plugin_item(state: &mut WorkbenchState, idx: usize) {
    let resolved = state.controller.try_borrow().ok().and_then(|controller| {
        let snap = controller.plugin_snapshot();
        let item = snap.contributions.status_bar_items.get(idx)?;
        if let Some(cid) = item.command_id.as_deref() {
            if let Some(cmd) = snap.find_active_command(cid) {
                return Some((
                    Some(cmd.id.clone()),
                    format!("[{}] {}", cmd.plugin_id, cmd.title),
                ));
            }
            return Some((
                None,
                format!("[{}] Command not found: {cid}", item.plugin_id),
            ));
        }
        let detail = if item.tooltip.is_empty() {
            item.text.clone()
        } else {
            item.tooltip.clone()
        };
        Some((None, format!("[{}] {detail}", item.plugin_id)))
    });
    if let Some((cmd_id, notice)) = resolved {
        if let Some(id) = cmd_id {
            state.shell.w6.quick_open.mru.record_command(&id);
        }
        state.shell.notice = Some(notice);
    }
}

/// Applies a manual per-tab language override and triggers immediate syntax re-highlighting.
fn apply_language_override(state: &mut WorkbenchState, idx: u8) {
    let options = super::pickers::language_options();
    let Some(option) = options.get(idx as usize).copied() else {
        state.shell.statusbar_picker.close();
        return;
    };
    let label = crate::workbench_app::i18n::display_language_name(option.label);
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.set_active_language_override(Some(option.resolution)));
    state.shell.statusbar_picker.close();
    state.shell.notice = Some(match result {
        Ok(()) => tr_args("statusbar-language-switched", &[("label", ArgValue::Str(&label))]),
        Err(err) => tr_args("statusbar-language-override-unsupported", &[("label", ArgValue::Str(&err))]),
    });
}

/// Applies and persists the editor indentation width (`2`, `4`, or `8`) and spaces/tabs mode.
fn apply_indent(state: &mut WorkbenchState, size: u8, use_tabs: bool) -> Result<(), String> {
    let clamped = match size {
        2 => 2,
        8 => 8,
        _ => 4,
    };
    state
        .shell
        .settings
        .apply_jsonc_update("editor.tabSize", &clamped.to_string())?;
    state.shell.settings.tab_size = clamped;
    state.shell.statusbar_picker.indent_use_tabs = Some(use_tabs);
    state.shell.statusbar_picker.close();
    Ok(())
}

/// Applies and persists a new editor code font size while coalescing rebuilds for the frame.
fn apply_code_font_size(state: &mut WorkbenchState, next_px: u8) -> Result<(), String> {
    state
        .shell
        .settings
        .apply_jsonc_update("editor.fontSize", &next_px.to_string())?;
    state.shell.settings.font_size = next_px;
    state.shell.statusbar_picker.pending_font_rebuild = true;
    Ok(())
}

const fn picker_code(kind: StatusbarPickerKind) -> u8 {
    match kind {
        StatusbarPickerKind::CodeFontSize => 0,
        StatusbarPickerKind::Language => 1,
        StatusbarPickerKind::Encoding => 2,
        StatusbarPickerKind::Eol => 3,
        StatusbarPickerKind::Indent => 4,
        StatusbarPickerKind::LspStatus => 5,
        StatusbarPickerKind::VisibilityMenu => 6,
    }
}

const fn picker_from_code(raw: u64) -> Option<StatusbarPickerKind> {
    match raw {
        0 => Some(StatusbarPickerKind::CodeFontSize),
        1 => Some(StatusbarPickerKind::Language),
        2 => Some(StatusbarPickerKind::Encoding),
        3 => Some(StatusbarPickerKind::Eol),
        4 => Some(StatusbarPickerKind::Indent),
        5 => Some(StatusbarPickerKind::LspStatus),
        6 => Some(StatusbarPickerKind::VisibilityMenu),
        _ => None,
    }
}
