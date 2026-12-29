// @author kongweiguang
#![deny(unsafe_code)]

//! Statusbar messages, lossless route encoding, and reducer handlers.

use kode_buffer::{LineEnding, TextEncoding};
use kode_core::i18n::ArgValue;
use kpui::kernel::RegisterError;
use kpui::prelude::{AppSetup, Route, ValueState};

use super::pickers::StatusbarPickerKind;
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::quick_open::QuickOpenMode;
use crate::workbench_app::shell_state::{
    ActiveInput, MAX_CODE_FONT_SIZE_PX, MIN_CODE_FONT_SIZE_PX, PanelId, StatusItemId,
    next_code_font_quick_cycle,
};

/// Compact typed actions emitted by Wave C statusbar pills, breadcrumbs, and pickers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusbarMsg {
    OpenProblems,
    FocusBreadcrumbs,
    OpenGoToLine,
    QuickCycleFontSize,
    SetFontSize(u8),
    SetTabSize(u8),
    SetEol(u8),
    SetEncoding(u8),
    SetLanguage(u8),
    TogglePicker(StatusbarPickerKind),
    ClosePicker,
    ToggleVisibility(StatusItemId),
    ResetVisibility,
    BreadcrumbClick(usize),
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
            Self::SetEol(idx) => 105 | ((idx as u64) << 8),
            Self::SetEncoding(idx) => 106 | ((idx as u64) << 8),
            Self::SetLanguage(idx) => 107 | ((idx as u64) << 8),
            Self::TogglePicker(kind) => 102 | ((picker_code(kind) as u64) << 8),
            Self::ClosePicker => 5,
            Self::ToggleVisibility(item) => 103 | ((item as u64) << 8),
            Self::ResetVisibility => 6,
            Self::BreadcrumbClick(idx) => 104 | ((idx as u64) << 8),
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
            105 => Self::SetEol(arg as u8),
            106 => Self::SetEncoding(arg as u8),
            107 => Self::SetLanguage(arg as u8),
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
            state
                .shell
                .w6
                .quick_open
                .open_with_mode(QuickOpenMode::GoToLine);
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
        StatusbarMsg::SetTabSize(size) => return apply_tab_size(state, size),
        StatusbarMsg::SetEol(idx) => apply_eol_choice(state, idx),
        StatusbarMsg::SetEncoding(idx) => apply_encoding_choice(state, idx),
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
        StatusbarMsg::BreadcrumbClick(idx) => open_breadcrumb_dropdown(state, idx),
        StatusbarMsg::DismissNotice => state.shell.notice = None,
        StatusbarMsg::Noop => {}
    }
    Ok(())
}

/// Applies a line-ending metadata update to the active buffer and reports the outcome.
fn apply_eol_choice(state: &mut WorkbenchState, idx: u8) {
    state.shell.statusbar_picker.close();
    let Some(target) = line_ending_from_index(idx) else {
        let label = super::pickers::EOL_OPTIONS
            .get(idx as usize)
            .copied()
            .unwrap_or("unknown");
        state.shell.notice = Some(tr_args(
            "statusbar-eol-unsupported",
            &[("label", ArgValue::Str(label))],
        ));
        return;
    };
    let label = super::pickers::EOL_OPTIONS[idx as usize];
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.set_active_line_ending(target));
    state.shell.notice = Some(match result {
        Ok(()) => tr_args("statusbar-eol-switched", &[("label", ArgValue::Str(label))]),
        Err(err) => tr_args("statusbar-eol-failed", &[("err", ArgValue::Str(&err))]),
    });
}

/// Applies an encoding metadata update to the active buffer, or emits an honest notice when unsupported.
fn apply_encoding_choice(state: &mut WorkbenchState, idx: u8) {
    state.shell.statusbar_picker.close();
    let Some(target) = text_encoding_from_index(idx) else {
        let label = super::pickers::ENCODING_OPTIONS
            .get(idx as usize)
            .copied()
            .unwrap_or("unknown");
        state.shell.notice = Some(tr_args(
            "statusbar-encoding-switch-unsupported",
            &[("label", ArgValue::Str(label))],
        ));
        return;
    };
    let label = super::pickers::ENCODING_OPTIONS[idx as usize];
    let result = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())
        .and_then(|mut c| c.set_active_encoding(target));
    state.shell.notice = Some(match result {
        Ok(()) => tr_args(
            "statusbar-encoding-switched",
            &[("label", ArgValue::Str(label))],
        ),
        Err(err) => tr_args(
            "statusbar-encoding-failed",
            &[("err", ArgValue::Str(&err))],
        ),
    });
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

/// Maps an `EOL_OPTIONS` index to its `LineEnding` variant.
const fn line_ending_from_index(idx: u8) -> Option<LineEnding> {
    match idx {
        0 => Some(LineEnding::Lf),
        1 => Some(LineEnding::CrLf),
        _ => None,
    }
}

/// Maps an `ENCODING_OPTIONS` index to its `TextEncoding` variant.
const fn text_encoding_from_index(idx: u8) -> Option<TextEncoding> {
    match idx {
        0 => Some(TextEncoding::Utf8),
        1 => Some(TextEncoding::Utf16Le),
        2 => Some(TextEncoding::Utf16Be),
        3 => Some(TextEncoding::Gbk),
        4 => Some(TextEncoding::Gb18030),
        5 => Some(TextEncoding::ShiftJis),
        _ => None,
    }
}

/// Applies and persists the editor indentation width (`2`, `4`, or `8` spaces).
fn apply_tab_size(state: &mut WorkbenchState, size: u8) -> Result<(), String> {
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
    state.shell.statusbar_picker.close();
    Ok(())
}

/// Starts an async generation-gated sibling listing for the clicked breadcrumb segment.
fn open_breadcrumb_dropdown(state: &mut WorkbenchState, idx: usize) {
    state.shell.statusbar_picker.close();
    if let Ok(c) = state.controller.try_borrow() {
        let segments = super::breadcrumbs::parse_breadcrumb_segments(&c.active_relative_path(), &[]);
        let target_dir = segments
            .get(idx)
            .map(|seg| match &seg.kind {
                super::types::SegmentKind::Dir(rel) => c.workspace_root_path().join(rel),
                super::types::SegmentKind::File(rel) => {
                    let full = c.workspace_root_path().join(rel);
                    full.parent().map_or_else(
                        || c.workspace_root_path().to_path_buf(),
                        std::path::Path::to_path_buf,
                    )
                }
                super::types::SegmentKind::Symbol { .. } => {
                    std::path::PathBuf::from(c.active_entry_base_dir())
                }
            })
            .unwrap_or_else(|| std::path::PathBuf::from(c.active_entry_base_dir()));
        let _ = state.shell.breadcrumb_dropdown.begin_load(idx, target_dir);
    }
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
