// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `PreviewAction(u64)` route encoding and handlers for interactive Markdown previews.

use kpui::platform::PlatformCommand;

use super::WorkbenchState;
use crate::workbench_app::controller::KodeWorkbench;

fn with_controller(
    state: &WorkbenchState,
    f: impl FnOnce(&mut KodeWorkbench) -> Result<(), String>,
) -> Result<(), String> {
    let mut c = state
        .controller
        .try_borrow_mut()
        .map_err(|_| "workbench controller is already borrowed".to_string())?;
    f(&mut c)
}

const TAG_SHIFT: u32 = 56;
const PAYLOAD_MASK: u64 = (1_u64 << TAG_SHIFT) - 1;
const TAG_TOGGLE_TOC: u64 = 1;
const TAG_PIN_TOC: u64 = 2;
const TAG_COPY_CODE: u64 = 3;
const TAG_TOGGLE_TASK: u64 = 4;
const TAG_JUMP_HEADING: u64 = 5;

/// Encodes toggling the Markdown TOC rail visibility.
#[cfg(test)]
pub(crate) const fn encode_toggle_toc() -> u64 {
    TAG_TOGGLE_TOC << TAG_SHIFT
}

/// Encodes pinning or unpinning the Markdown TOC rail.
#[cfg(test)]
#[allow(dead_code, reason = "Retained test encoder for TOC pin route")]
pub(crate) const fn encode_pin_toc() -> u64 {
    TAG_PIN_TOC << TAG_SHIFT
}

/// Encodes copying the raw text of fenced code block `block_index`.
pub(crate) const fn encode_copy_code(block_index: usize) -> u64 {
    (TAG_COPY_CODE << TAG_SHIFT) | ((block_index as u64) & PAYLOAD_MASK)
}

/// Encodes toggling a GFM task checkbox on 1-based `source_line`.
pub(crate) const fn encode_toggle_task(source_line: u64) -> u64 {
    (TAG_TOGGLE_TASK << TAG_SHIFT) | (source_line & PAYLOAD_MASK)
}

/// Encodes jumping both Source and Markdown preview to heading `source_line` (1-based).
pub(crate) const fn encode_jump_heading(source_line: u64) -> u64 {
    (TAG_JUMP_HEADING << TAG_SHIFT) | (source_line & PAYLOAD_MASK)
}

/// Dispatches one interactive preview route payload cleanly against the active Markdown buffer.
pub(super) fn handle_preview_action(state: &mut WorkbenchState, raw: u64) -> Result<(), String> {
    let tag = raw >> TAG_SHIFT;
    let payload = raw & PAYLOAD_MASK;
    match tag {
        TAG_TOGGLE_TOC => with_controller(state, |c| {
            c.toggle_preview_toc();
            Ok(())
        }),
        TAG_PIN_TOC => with_controller(state, |c| {
            c.toggle_preview_toc_pin();
            Ok(())
        }),
        TAG_COPY_CODE => {
            let copied = state
                .controller
                .try_borrow_mut()
                .ok()
                .and_then(|mut c| c.copy_preview_code_block(payload as usize));
            if let Some(text) = copied {
                if state.window_id.is_defined() {
                    state
                        .pending_commands
                        .push(PlatformCommand::SetClipboardText { text });
                }
                state.shell.notice = Some("Copied code block".to_owned());
            }
            Ok(())
        }
        TAG_TOGGLE_TASK => with_controller(state, |c| c.toggle_preview_task_checkbox(payload)),
        TAG_JUMP_HEADING => with_controller(state, |c| {
            let target_line = payload.max(1);
            c.jump_to_line_col(target_line.saturating_sub(1), 0);
            let _ = c.sync_preview_from_source();
            Ok(())
        }),
        _ => Ok(()),
    }
}
