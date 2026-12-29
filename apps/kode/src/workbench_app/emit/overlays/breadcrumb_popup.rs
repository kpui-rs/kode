// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored interactive breadcrumb dropdown overlay supporting directory siblings, symbol jumps,
//! keyboard navigation (`Up`/`Down`/`Enter`/`Escape`), and click-outside dismissal.
//!
//! Gate 3 wiring: add `pub(crate) mod breadcrumb_popup;` + `breadcrumb_popup::emit(writer, context);`
//! in `emit/overlays.rs`, and call `handle_breadcrumb_popup_key` in `input/routing.rs`.

use kpui::kit::Anchored;
use kpui::prelude::SlotWriter;

use crate::workbench_app::emit::common::{RenderContext, key};
use crate::workbench_app::emit::statusbar::actions::StatusbarMsg;
#[cfg(test)]
use crate::workbench_app::emit::statusbar::actions::dd11;
use crate::workbench_app::emit::statusbar::breadcrumbs::BreadcrumbDropdownState;
use crate::icons::KodeIcon;
#[cfg(test)]
use crate::workbench_app::messages::WorkbenchState;

const POPUP_WIDTH_PX: f32 = 240.0;
const ROW_HEIGHT_PX: f32 = 24.0;
const MAX_VISIBLE_ROWS: usize = 12;
const STATUSBAR_CLEARANCE_PX: f32 = 30.0;
#[cfg(test)]
const VK_ESCAPE: u32 = 0x1B;
#[cfg(test)]
const VK_RETURN: u32 = 0x0D;
#[cfg(test)]
const VK_UP: u32 = 0x26;
#[cfg(test)]
const VK_DOWN: u32 = 0x28;

/// Computes clamped popup origin `(x, y, height)` anchored above the clicked breadcrumb segment.
#[must_use]
pub(crate) fn compute_breadcrumb_popup_rect(
    segment_index: usize,
    entry_count: usize,
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32, f32) {
    let rows = entry_count.clamp(1, MAX_VISIBLE_ROWS) as f32;
    let height = (rows * ROW_HEIGHT_PX + 12.0).min((viewport_h - 60.0).max(48.0));
    let raw_x = 76.0 + segment_index as f32 * 84.0;
    let x = raw_x.clamp(8.0, (viewport_w - POPUP_WIDTH_PX - 8.0).max(8.0));
    let y = (viewport_h - STATUSBAR_CLEARANCE_PX - height).max(8.0);
    (x, y, height)
}

/// Emits the anchored breadcrumb dropdown card when `state.shell.breadcrumb_dropdown.open`.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    emit_with_state(writer, context, &context.shell.breadcrumb_dropdown);
}

/// Emits the breadcrumb dropdown for an explicit state snapshot (also used in headless tests).
pub(crate) fn emit_with_state(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &BreadcrumbDropdownState,
) {
    if !state.open {
        return;
    }
    let styles = &context.styles.statusbar;
    let sb = &context.routes.statusbar;
    let seg_idx = state.focused_index.unwrap_or(0);
    let (x, y, _height) = compute_breadcrumb_popup_rect(
        seg_idx,
        state.entries.len(),
        context.viewport.width.0,
        context.viewport.height.0,
    );
    let scrim = key("kode/overlay/breadcrumb_popup/scrim");
    let card = key("kode/overlay/breadcrumb_popup/card");

    writer.begin_container(scrim, context.styles.shell.controls.popup_scrim);
    writer.on_click(sb.bind(StatusbarMsg::BreadcrumbClose.encode()));
    writer.begin_container(card, styles.picker_card);
    writer.on_click(sb.bind(StatusbarMsg::Noop.encode()));
    Anchored::apply_offset(writer, x, y);

    if state.loading {
        writer.text_static(card.child(1), styles.text_dim, "Loading...");
    } else if let Some(err) = &state.error {
        writer.text_styled(card.child(1), styles.text_tnum_error, err);
    } else if state.entries.is_empty() {
        writer.text_static(card.child(1), styles.text_dim, "Empty");
    } else {
        let start = state.selected.saturating_sub(MAX_VISIBLE_ROWS.saturating_sub(1));
        for (slot, (idx, entry)) in state
            .entries
            .iter()
            .enumerate()
            .skip(start)
            .take(MAX_VISIBLE_ROWS)
            .enumerate()
        {
            let row = card.child(10 + slot as u64);
            let row_style = if idx == state.selected {
                context.styles.shell.dock.tree_row_selected
            } else {
                styles.picker_row
            };
            let icon = if entry.is_dir {
                KodeIcon::Folder
            } else if entry.line.is_some() {
                KodeIcon::Code
            } else {
                KodeIcon::File
            };
            writer.begin_container(row, row_style);
            writer.on_click(sb.bind(StatusbarMsg::BreadcrumbAccept(idx).encode()));
            writer.icon_source(row.child(1), icon.source(), styles.text_dim);
            writer.text_styled(row.child(2), styles.text_muted, &entry.label);
            if let Some(line) = entry.line {
                let suffix = format!(":{line}");
                writer.text_styled(row.child(3), styles.text_tnum_dim, &suffix);
            }
            writer.end();
        }
    }

    writer.end();
    writer.end();
}

/// Handles `Up`/`Down`/`Enter`/`Escape` while the breadcrumb dropdown overlay is open.
#[cfg(test)]
pub(crate) fn handle_breadcrumb_popup_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    if !state.shell.breadcrumb_dropdown.open {
        return false;
    }
    let _ = dd11::poll_breadcrumb_loads(state);
    match virtual_key {
        VK_ESCAPE => {
            state.shell.breadcrumb_dropdown.close();
            true
        }
        VK_UP => {
            let _ = crate::workbench_app::emit::statusbar::actions::reduce_statusbar(
                state,
                StatusbarMsg::BreadcrumbMove(-1),
            );
            true
        }
        VK_DOWN => {
            let _ = crate::workbench_app::emit::statusbar::actions::reduce_statusbar(
                state,
                StatusbarMsg::BreadcrumbMove(1),
            );
            true
        }
        VK_RETURN => {
            let sel = state.shell.breadcrumb_dropdown.selected;
            let _ = crate::workbench_app::emit::statusbar::actions::reduce_statusbar(
                state,
                StatusbarMsg::BreadcrumbAccept(sel),
            );
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP, compute_breadcrumb_popup_rect,
        handle_breadcrumb_popup_key,
    };
    use crate::workbench_app::emit::statusbar::breadcrumbs::BreadcrumbDropdownEntry;
    use crate::workbench_app::messages::WorkbenchState;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    #[test]
    fn breadcrumb_popup_clamps_inside_viewport_bounds() {
        let (x, y, h) = compute_breadcrumb_popup_rect(0, 4, 1280.0, 820.0);
        assert!(x >= 8.0 && x + 240.0 <= 1280.0);
        assert!(y >= 8.0 && y + h <= 820.0);

        let (right_x, small_y, small_h) = compute_breadcrumb_popup_rect(20, 40, 480.0, 260.0);
        assert!(right_x + 240.0 <= 480.0);
        assert!(small_y >= 8.0 && small_y + small_h <= 260.0);
    }

    #[test]
    fn breadcrumb_popup_keyboard_navigates_and_dismisses() {
        let dir = std::env::temp_dir().join(format!("kode-dd11-bc-key-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let wb = crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("wb: {e}"));
        let mut state =
            WorkbenchState::new(Rc::new(RefCell::new(wb)), kpui::types::WindowId::INVALID);
        let (gen_id, _cancel) = state.shell.breadcrumb_dropdown.begin_load(0, dir.clone());
        let _ = state.shell.breadcrumb_dropdown.apply_load_result(
            gen_id,
            Ok(vec![
                BreadcrumbDropdownEntry {
                    label: "one.rs".to_owned(),
                    path: PathBuf::from("one.rs"),
                    is_dir: false,
                    line: None,
                },
                BreadcrumbDropdownEntry {
                    label: "two.rs".to_owned(),
                    path: PathBuf::from("two.rs"),
                    is_dir: false,
                    line: None,
                },
            ]),
        );
        assert!(handle_breadcrumb_popup_key(&mut state, VK_DOWN));
        assert_eq!(state.shell.breadcrumb_dropdown.selected, 1);
        assert!(handle_breadcrumb_popup_key(&mut state, VK_UP));
        assert_eq!(state.shell.breadcrumb_dropdown.selected, 0);
        assert!(handle_breadcrumb_popup_key(&mut state, VK_ESCAPE));
        assert!(!state.shell.breadcrumb_dropdown.open);
        assert!(!handle_breadcrumb_popup_key(&mut state, VK_RETURN));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn breadcrumb_popup_emits_anchored_card_when_open() {
        use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

        let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
        let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
        let mut session = crate::fixture::create_workbench_runtime(
            &settings,
            host,
            env!("CARGO_MANIFEST_DIR"),
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("init failed: {e}"));
        let _ = session.dispatch_message(
            crate::workbench_app::messages::WorkbenchMsg::Statusbar(
                super::StatusbarMsg::BreadcrumbClick(0),
            ),
        );
        let _ = session.runtime.rebuild_frame();
        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.status)
            .unwrap_or_else(|| panic!("missing status scope slots"));
        let card = NodeKey::from_str("kode/overlay/breadcrumb_popup/card");
        assert!(
            slots.iter().any(|slot| slot.key == card),
            "expected emitted breadcrumb popup card slot"
        );
    }
}
