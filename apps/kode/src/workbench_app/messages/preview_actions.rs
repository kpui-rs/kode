// @author kongweiguang
#![deny(unsafe_code)]

//! Compact `PreviewAction(u64)` route encoding and handlers for interactive Markdown previews.

use std::path::Path;

use kode_core::i18n::ArgValue;
use kode_preview::{InlineLink, LinkKind};
use kpui::platform::PlatformCommand;

use super::WorkbenchState;
use crate::workbench_app::controller::KodeWorkbench;
use crate::workbench_app::i18n::tr_args;
use crate::workbench_app::services::notifications::ToastSeverity;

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
const LINK_INDEX_BITS: u32 = 16;
const LINK_INDEX_MASK: u64 = (1_u64 << LINK_INDEX_BITS) - 1;
const TAG_TOGGLE_TOC: u64 = 1;
const TAG_PIN_TOC: u64 = 2;
const TAG_COPY_CODE: u64 = 3;
const TAG_TOGGLE_TASK: u64 = 4;
const TAG_JUMP_HEADING: u64 = 5;
const TAG_ACTIVATE_LINK: u64 = 6;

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

/// Encodes activating hyperlink `(block_index, link_index)` inside the active Markdown preview.
pub(crate) const fn encode_activate_link(block_index: usize, link_index: usize) -> u64 {
    let packed = (((block_index as u64) << LINK_INDEX_BITS) | ((link_index as u64) & LINK_INDEX_MASK))
        & PAYLOAD_MASK;
    (TAG_ACTIVATE_LINK << TAG_SHIFT) | packed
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
            let _ = c.jump_preview_to_line(target_line);
            Ok(())
        }),
        TAG_ACTIVATE_LINK => {
            let block_idx = (payload >> LINK_INDEX_BITS) as usize;
            let link_idx = (payload & LINK_INDEX_MASK) as usize;
            handle_activate_link(state, block_idx, link_idx)
        }
        _ => Ok(()),
    }
}

/// Handles `#anchor`, workspace-relative file links, and safe external URL copy/inspection.
fn handle_activate_link(
    state: &mut WorkbenchState,
    block_idx: usize,
    link_idx: usize,
) -> Result<(), String> {
    let link_opt: Option<InlineLink> = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.preview_link_at(block_idx, link_idx));
    let Some(link) = link_opt else {
        return Ok(());
    };
    match link.kind {
        LinkKind::Anchor => handle_anchor_link(state, &link.url),
        LinkKind::LocalFile => handle_local_file_link(state, &link.url),
        LinkKind::External => {
            if state.window_id.is_defined() {
                state
                    .pending_commands
                    .push(PlatformCommand::SetClipboardText {
                        text: link.url.clone(),
                    });
            }
            let msg = tr_args("editor-preview-link-copied", &[("url", ArgValue::Str(&link.url))]);
            push_preview_toast(state, ToastSeverity::Info, msg);
            Ok(())
        }
    }
}

fn handle_anchor_link(state: &mut WorkbenchState, raw_url: &str) -> Result<(), String> {
    let resolved = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|c| c.preview_heading_line_for_anchor(raw_url));
    if let Some(target_line) = resolved {
        with_controller(state, |c| {
            c.jump_to_line_col(target_line.saturating_sub(1), 0);
            let _ = c.jump_preview_to_line(target_line);
            Ok(())
        })
    } else {
        let msg = tr_args(
            "editor-preview-link-anchor-missing",
            &[("anchor", ArgValue::Str(raw_url))],
        );
        push_preview_toast(state, ToastSeverity::Warning, msg);
        Ok(())
    }
}

fn handle_local_file_link(state: &mut WorkbenchState, href: &str) -> Result<(), String> {
    let (workspace_root, active_path) = match state.controller.try_borrow() {
        Ok(c) => {
            let root = c.workspace_root_path().to_path_buf();
            let active = c
                .active_tab()
                .map(|t| t.display_path().to_owned())
                .unwrap_or_default();
            (root, active)
        }
        Err(_) => return Ok(()),
    };
    let md_dir = if active_path.is_empty() {
        workspace_root.clone()
    } else {
        let active = Path::new(&active_path);
        let full = if active.is_absolute() {
            active.to_path_buf()
        } else {
            workspace_root.join(active)
        };
        full.parent().unwrap_or(&workspace_root).to_path_buf()
    };
    let Some((rel, anchor)) = kode_preview::resolve_local_markdown_link(&workspace_root, &md_dir, href)
    else {
        let msg = tr_args(
            "editor-preview-link-blocked",
            &[("path", ArgValue::Str(href))],
        );
        push_preview_toast(state, ToastSeverity::Warning, msg);
        return Ok(());
    };
    let full_target = workspace_root.join(&rel);
    if !full_target.is_file() {
        let msg = tr_args(
            "editor-preview-link-file-missing",
            &[("path", ArgValue::Str(&rel))],
        );
        push_preview_toast(state, ToastSeverity::Warning, msg);
        return Ok(());
    }
    let path_id = state.paths.try_borrow_mut().map(|mut p| p.intern(&rel)).ok();
    let Some(path_id) = path_id else {
        return Ok(());
    };
    let open_res = with_controller(state, |c| {
        let path_str = state
            .paths
            .try_borrow()
            .ok()
            .and_then(|p| p.get(path_id).map(str::to_owned))
            .ok_or_else(|| "missing interned link path".to_owned())?;
        c.open_file(&path_str).map(|_| ())
    });
    if let Err(err) = open_res {
        push_preview_toast(state, ToastSeverity::Warning, err);
        return Ok(());
    }
    if let Some(slug) = anchor {
        let _ = handle_anchor_link(state, &slug);
    }
    Ok(())
}

fn push_preview_toast(state: &mut WorkbenchState, severity: ToastSeverity, msg: String) {
    state.shell.notifications.push_bridged_notice(
        severity,
        &msg,
        "Markdown",
        super::feedback::current_epoch_ms(),
    );
    state.shell.notice = Some(msg);
}
