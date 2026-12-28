// @author kongweiguang
#![deny(unsafe_code)]

//! Terminal pointer link-open and keyboard chord routing extracted from `pointer_bridge.rs`.

use kpui::platform::PlatformCommand;
use kpui::prelude::{EventCtx, LocalNodeKey, NodeKey, Point, Px};

use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::shell_state::{ActiveInput, PanelId};
use crate::workbench_app::terminal::links::{ResolvedLinkAction, open_safe_url};

const TERMINAL_GRID_KEY: NodeKey = NodeKey::from_str("kode/terminal/root").child(2);
const TERMINAL_ROW_KEY_BASE: u64 = 100;
const VK_F: u32 = 0x46;

/// Routes text input into the terminal find bar when open, or forwards UTF-8 bytes to the PTY.
pub(super) fn handle_terminal_text_input(state: &mut WorkbenchState, text: &str) -> bool {
    if let Ok(mut controller) = state.controller.try_borrow_mut()
        && controller.terminal_slot().is_find_open()
    {
        controller.terminal_slot_mut().append_find_query(text);
        return true;
    }
    let Ok(controller) = state.controller.try_borrow() else {
        return false;
    };
    super::terminal::send_text(controller.terminal_slot(), text).is_ok()
}

/// Handles `Ctrl+Shift+C/V/K/F`, `Ctrl+Up/Down` OSC-133 jump, and find navigation inside terminal.
pub(super) fn handle_terminal_chord(
    state: &mut WorkbenchState,
    virtual_key: u32,
    modifiers: u16,
) -> Option<bool> {
    let diff = super::diff_toolbar_active(state);
    if !state
        .shell
        .is_panel_effectively_visible(PanelId::Terminal, diff)
    {
        return None;
    }
    let exact = modifiers & 0x0F;
    if (exact == super::MOD_CONTROL || exact == (super::MOD_CONTROL | super::MOD_SHIFT))
        && virtual_key == VK_F
    {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        let query = controller
            .terminal_slot()
            .selected_text()
            .unwrap_or_default();
        controller.terminal_slot_mut().open_find_with_query(query);
        return Some(true);
    }
    if exact == super::MOD_CONTROL && (virtual_key == super::VK_UP || virtual_key == super::VK_DOWN)
    {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        let jumped = if virtual_key == super::VK_UP {
            controller.terminal_slot_mut().jump_prev_command()
        } else {
            controller.terminal_slot_mut().jump_next_command()
        };
        return jumped.is_some().then_some(true);
    }
    if let Ok(mut controller) = state.controller.try_borrow_mut()
        && controller.terminal_slot().is_find_open()
    {
        if virtual_key == super::VK_ESCAPE && exact == 0 {
            controller.terminal_slot_mut().close_find();
            return Some(true);
        }
        if virtual_key == super::VK_BACK && exact == 0 {
            controller.terminal_slot_mut().pop_find_query();
            return Some(true);
        }
        if virtual_key == super::VK_RETURN && exact == 0 {
            let _ = controller.terminal_slot_mut().find_next_match();
            return Some(true);
        }
        if virtual_key == super::VK_RETURN && exact == super::MOD_SHIFT {
            let _ = controller.terminal_slot_mut().find_prev_match();
            return Some(true);
        }
    }
    let outcome = {
        let mut controller = state.controller.try_borrow_mut().ok()?;
        super::terminal::handle_terminal_key(controller.terminal_slot_mut(), virtual_key, modifiers)
    };
    match outcome {
        super::terminal::TerminalKeyOutcome::Unhandled => None,
        super::terminal::TerminalKeyOutcome::SentBytes
        | super::terminal::TerminalKeyOutcome::ClearedScrollback => Some(true),
        super::terminal::TerminalKeyOutcome::Copy(Some(text)) => {
            state
                .pending_commands
                .push(PlatformCommand::SetClipboardText { text });
            Some(true)
        }
        super::terminal::TerminalKeyOutcome::Copy(None) => Some(true),
        super::terminal::TerminalKeyOutcome::PasteRequest => {
            if state.window_id.is_defined() {
                state
                    .pending_commands
                    .push(PlatformCommand::RequestClipboardText {
                        window: state.window_id,
                    });
            }
            Some(true)
        }
    }
}

/// Resolves and opens a safe URL or workspace `file:line[:col]` link on `Ctrl+Click`.
pub(super) fn try_open_terminal_link(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
    row_idx: usize,
    fallback_col: usize,
    visible_rows: usize,
) -> bool {
    let row_key = TERMINAL_GRID_KEY.child(TERMINAL_ROW_KEY_BASE.saturating_add(row_idx as u64));
    let hit_byte = ctx
        .text_hit_test(LocalNodeKey::semantic(row_key.child(2)), pt)
        .map(|caret| caret.byte_offset());
    let action = state.controller.try_borrow().ok().and_then(|c| {
        let slot = c.terminal_slot();
        let byte_offset = hit_byte.unwrap_or_else(|| {
            let screen = slot.screen_view(visible_rows);
            let line = screen.lines.get(row_idx).map_or("", String::as_str);
            terminal_col_to_byte(line, fallback_col)
        });
        slot.resolve_link_at(row_idx, byte_offset, visible_rows)
    });
    match action {
        Some(ResolvedLinkAction::OpenUrl(url)) => {
            let _ = open_safe_url(&url);
            true
        }
        Some(ResolvedLinkAction::OpenFile {
            relative_path,
            line,
            col,
        }) => {
            let opened = state.controller.try_borrow_mut().ok().is_some_and(|mut c| {
                if c.is_diff_toolbar_active() {
                    c.git_log_mut().close_diff();
                    c.sync_diff_active();
                }
                c.open_file_at(&relative_path, line, col).is_ok()
            });
            if opened {
                state.shell.preview_active = false;
                state.shell.active_input = ActiveInput::Editor;
            }
            opened
        }
        None => false,
    }
}

/// Resolves a window-logical pointer position inside the visible terminal grid.
pub(super) fn resolve_terminal_hit(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    pt: Point<Px>,
) -> Option<(usize, usize, usize)> {
    let diff = super::diff_toolbar_active(state);
    if !state
        .shell
        .is_panel_effectively_visible(PanelId::Terminal, diff)
    {
        return None;
    }
    let grid_bounds = ctx.node_bounds(LocalNodeKey::semantic(TERMINAL_GRID_KEY))?;
    if pt.x.0 < grid_bounds.origin.x.0
        || pt.x.0 >= grid_bounds.origin.x.0 + grid_bounds.size.width.0
        || pt.y.0 < grid_bounds.origin.y.0
        || pt.y.0 >= grid_bounds.origin.y.0 + grid_bounds.size.height.0
    {
        return None;
    }
    let visible_rows = super::super::emit::bottom::MAX_TERMINAL_VISIBLE_ROWS;
    let term_rows = state
        .controller
        .try_borrow()
        .ok()
        .map_or(visible_rows, |c| {
            c.terminal_visible_rows().clamp(1, visible_rows)
        });
    for row_idx in 0..term_rows {
        let row_key = TERMINAL_GRID_KEY.child(TERMINAL_ROW_KEY_BASE.saturating_add(row_idx as u64));
        let Some(row_bounds) = ctx.node_bounds(LocalNodeKey::semantic(row_key)) else {
            break;
        };
        if pt.y.0 >= row_bounds.origin.y.0
            && pt.y.0 < row_bounds.origin.y.0 + row_bounds.size.height.0
        {
            let text_key = LocalNodeKey::semantic(row_key.child(2));
            let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(
                state.shell.settings.font_size.max(8),
            ))
            .cell_width_px();
            let (col, max_rows) = state.controller.try_borrow().ok().map_or(
                (
                    ((pt.x.0 - row_bounds.origin.x.0).max(0.0) / cell_w).floor() as usize,
                    term_rows,
                ),
                |c| {
                    let screen = c.terminal_slot().screen_view(term_rows);
                    let row_text = screen.lines.get(row_idx).map_or("", String::as_str);
                    let cell_col = ctx
                        .text_hit_test(text_key, pt)
                        .map(|caret| {
                            crate::workbench_app::terminal::byte_offset_to_cell_col(
                                row_text,
                                caret.byte_offset(),
                            )
                        })
                        .unwrap_or_else(|| {
                            let rel_x = (pt.x.0 - row_bounds.origin.x.0).max(0.0);
                            (rel_x / cell_w).floor() as usize
                        });
                    (cell_col, term_rows)
                },
            );
            return Some((row_idx, col, max_rows));
        }
    }
    None
}

/// Opens the editor right-click context menu when secondary-clicking inside the editor surface.
///
/// Resolves the spatial target first so a click on blank chrome or the Explorer is a clean miss
/// that never changes keyboard focus or dismisses anything.
pub(super) fn handle_editor_secondary_down(
    state: &mut WorkbenchState,
    ctx: &EventCtx<'_>,
    position: Point<Px>,
    visible_lines: &[u64],
) -> bool {
    let target = super::editor::pointer::resolve_pointer_target(ctx, position, visible_lines);
    handle_editor_secondary_target(state, target, position)
}

/// Applies an already-resolved secondary-click target.
///
/// On a real editor hit this transfers keyboard focus into the editor (via the canonical
/// `ShellState::focus_editor` helper), closes any popup, and anchors the context menu at the
/// click point. On a miss it returns `false` and leaves every focus owner untouched.
pub(crate) fn handle_editor_secondary_target(
    state: &mut WorkbenchState,
    target: super::editor::EditorPointerTarget,
    position: Point<Px>,
) -> bool {
    if matches!(target, super::editor::EditorPointerTarget::Outside) {
        return false;
    }
    if !super::focus::editor_document_active(state) {
        return false;
    }
    state.shell.focus_editor();
    state.shell.close_popup();
    state.shell.w6.editor_context_menu = Some((position.x.0, position.y.0));
    true
}

/// Maps a visual terminal column to its UTF-8 byte offset inside `line`.
fn terminal_col_to_byte(line: &str, target_col: usize) -> usize {
    let mut col = 0_usize;
    for (byte_idx, ch) in line.char_indices() {
        if col >= target_col {
            return byte_idx;
        }
        let mut buf = [0_u8; 4];
        col = col.saturating_add(crate::workbench_app::terminal::cluster_cell_width(
            ch.encode_utf8(&mut buf),
        ));
    }
    line.len()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use kode_terminal::{GridDelta, TermCell, TerminalRevision, TerminalSnapshotMeta};
    use kpui::host::HeadlessHost;
    use kpui::prelude::{Px, Size};
    use kpui::types::WindowId;

    use crate::fixture::create_workbench_runtime;
    use crate::workbench_app::messages::WorkbenchMsg;
    use crate::workbench_app::shell_state::PanelId;
    use kode_core::WorkbenchSettings;
    use kode_terminal::driver::TerminalTransport;

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kode-p79b-{label}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
        dir
    }

    fn verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1(label: &str, eol: &str) {
        let dir = temp_dir(label);
        let content =
            format!("pub fn a() {{}}{eol}pub fn b() {{}}{eol}pub fn target_line_3() {{}}{eol}");
        fs::write(dir.join("src/lib.rs"), content).unwrap_or_else(|e| panic!("write lib.rs: {e}"));
        let host = HeadlessHost::new(Size::new(Px(1280.0), Px(720.0)));
        let mut session =
            create_workbench_runtime(&WorkbenchSettings::default(), host, &dir, WindowId::INVALID)
                .unwrap_or_else(|e| panic!("runtime init: {e}"));
        session
            .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Terminal))
            .unwrap_or_else(|e| panic!("toggle terminal: {e}"));
        {
            let mut c = session.controller.borrow_mut();
            let id = c
                .terminal_slot_mut()
                .open(TerminalTransport::LoopbackForTests)
                .unwrap_or_else(|e| panic!("open terminal: {e}"));
            let line = "src/lib.rs:3:1";
            let mut delta = GridDelta::new(
                TerminalRevision::INITIAL,
                TerminalSnapshotMeta::new(TerminalRevision::new(1), line.len() as u16, 8),
            )
            .with_full_repaint(true);
            let cells: Vec<TermCell> = line
                .chars()
                .map(|ch| TermCell::from_char(ch, 0xFFFF_FFFF, 0, 0))
                .collect();
            assert!(delta.push_dirty_row(0, &cells));
            assert!(
                c.terminal_slot_mut()
                    .apply_mirror_delta_for_test(id, true, &delta)
            );
        }
        let byte_off = super::terminal_col_to_byte("src/lib.rs:3:1", 4);
        assert_eq!(byte_off, 4);
        let link = session
            .controller
            .borrow()
            .terminal_slot()
            .resolve_link_at(0, byte_off, 8);
        assert_eq!(
            link,
            Some(super::ResolvedLinkAction::OpenFile {
                relative_path: "src/lib.rs".to_string(),
                line: 3,
                col: 1,
            })
        );
        if let Some(super::ResolvedLinkAction::OpenFile {
            relative_path,
            line,
            col,
        }) = link
        {
            assert!(
                session
                    .controller
                    .borrow_mut()
                    .open_file_at(&relative_path, line, col)
                    .is_ok()
            );
        }
        let (ln, col_byte) = session
            .controller
            .borrow()
            .active_cursor_line_and_slice_byte()
            .unwrap_or_else(|| panic!("expected active cursor"));
        assert_eq!((ln, col_byte), (3, 0));
        drop(session);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_link_opens_lf_and_crlf_files_at_exact_line_and_col() {
        verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1("lf", "\n");
        verify_ctrl_click_opens_newly_opened_file_at_line_3_col_1("crlf", "\r\n");
    }
}
