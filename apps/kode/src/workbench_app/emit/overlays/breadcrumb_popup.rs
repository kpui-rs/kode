// @author kongweiguang
#![deny(unsafe_code)]

//! Anchored interactive breadcrumb dropdown overlay supporting directory siblings, symbol jumps,
//! keyboard navigation (`Up`/`Down`/`Enter`/`Escape`), and click-outside dismissal.

use kpui::kit::Anchored;
use kpui::prelude::SlotWriter;
use kpui::types::{LayoutOverride, LayoutOverrideFlags};

use crate::icons::KodeIcon;
use crate::icons::file_icons::EntryKind;
use crate::workbench_app::chrome::tokens::{FILE_ICON_GRID_PX, UI_FONT};
use crate::workbench_app::emit::common::{RenderContext, key};
use crate::workbench_app::emit::statusbar::actions::StatusbarMsg;
use crate::workbench_app::emit::statusbar::actions::breadcrumbs_outline;
use crate::workbench_app::emit::statusbar::breadcrumbs::BreadcrumbDropdownState;
use crate::workbench_app::messages::WorkbenchState;
use crate::workbench_app::theme::UiTheme;

/// Returns the uniform square pixel box for breadcrumb popup file/folder icons.
///
/// Matches Explorer's `14..=16px` icon sizing (`16px` at default `13px` UI font).
fn popup_entry_icon_px(ui_font_size: u8) -> f32 {
    let clamped = f32::from(ui_font_size.clamp(12, 16));
    (FILE_ICON_GRID_PX * clamped / UI_FONT).round().max(14.0)
}

const POPUP_WIDTH_PX: f32 = 240.0;
const ROW_HEIGHT_PX: f32 = 24.0;
const MAX_VISIBLE_ROWS: usize = 12;
const STATUSBAR_GAP_PX: f32 = 6.0;
const VK_ESCAPE: u32 = 0x1B;
const VK_RETURN: u32 = 0x0D;
const VK_UP: u32 = 0x26;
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
    let safe_h = super::context_menu::status_bar_safe_viewport(kpui::prelude::Size::new(
        kpui::prelude::Px(viewport_w),
        kpui::prelude::Px(viewport_h),
    ))
    .height
    .0;
    let y = (safe_h - STATUSBAR_GAP_PX - height).max(8.0);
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
    super::mark_scrim_a11y(writer);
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
            emit_entry_row(
                writer,
                context,
                card.child(10 + slot as u64),
                idx,
                entry,
                idx == state.selected,
            );
        }
    }

    writer.end();
    writer.end();
}

/// Emits one breadcrumb popup row with Explorer-matched themed icon and polarity-aware blue selection.
fn emit_entry_row(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    row: kpui::prelude::NodeKey,
    idx: usize,
    entry: &crate::workbench_app::emit::statusbar::breadcrumbs::BreadcrumbDropdownEntry,
    is_selected: bool,
) {
    let styles = &context.styles.statusbar;
    let icon_px = popup_entry_icon_px(context.shell.settings.v5.ui_font_size);
    let selected_fg = if context.shell.theme == UiTheme::Dark {
        context.styles.text.white
    } else {
        context.styles.text.body
    };
    // Reuse Explorer's blue active row (`#2E436E` Dark / sky-blue Light) and `tree_row`
    // so selected and unselected rows share the exact 24px geometry without jitter.
    let row_style = if is_selected {
        context.styles.shell.dock.explorer_row_selected
    } else {
        context.styles.shell.dock.tree_row
    };
    let label_style = if is_selected {
        selected_fg
    } else {
        context.styles.text.body
    };
    let suffix_style = if is_selected {
        selected_fg
    } else {
        styles.text_tnum_dim
    };
    let (icon_source, icon_style) = if entry.line.is_some() {
        let fg = if is_selected { selected_fg } else { styles.text_dim };
        (KodeIcon::Code.source(), fg)
    } else {
        let entry_kind = if entry.is_dir {
            EntryKind::FolderCollapsed
        } else {
            EntryKind::File
        };
        crate::icons::theme::resolve_entry_icon(
            context.shell.settings.v5.icon_theme.as_str(),
            context.styles,
            &entry.label,
            entry_kind,
        )
    };
    writer.begin_container(row, row_style);
    writer.on_click(context.routes.statusbar.bind(StatusbarMsg::BreadcrumbAccept(idx).encode()));
    writer.icon_source(row.child(1), icon_source, icon_style);
    if let Ok(ov) = LayoutOverride::new_checked(
        icon_px,
        icon_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
    writer.text_styled(row.child(2), label_style, &entry.label);
    if let Some(line) = entry.line {
        let suffix = format!(":{line}");
        writer.text_styled(row.child(3), suffix_style, &suffix);
    }
    writer.end();
}

/// Handles `Up`/`Down`/`Enter`/`Escape` while the breadcrumb dropdown overlay is open.
pub(crate) fn handle_breadcrumb_popup_key(state: &mut WorkbenchState, virtual_key: u32) -> bool {
    if !state.shell.breadcrumb_dropdown.open {
        return false;
    }
    let _ = breadcrumbs_outline::poll_breadcrumb_loads(state);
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
        let status_h = crate::workbench_app::chrome::tokens::STATUS_HEIGHT;
        let (x, y, h) = compute_breadcrumb_popup_rect(0, 4, 1280.0, 820.0);
        assert!(x >= 8.0 && x + 240.0 <= 1280.0);
        assert!(y >= 8.0 && y + h <= 820.0 - status_h);

        let (right_x, small_y, small_h) = compute_breadcrumb_popup_rect(20, 40, 480.0, 260.0);
        assert!(right_x + 240.0 <= 480.0);
        assert!(small_y >= 8.0 && small_y + small_h <= 260.0 - status_h);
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
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or_else(|| panic!("missing overlay scope slots"));
        let card = NodeKey::from_str("kode/overlay/breadcrumb_popup/card");
        assert!(
            slots.iter().any(|slot| slot.key == card),
            "expected emitted breadcrumb popup card slot"
        );
    }

    #[derive(Debug)]
    struct WakeTestHost {
        viewport: kpui::prelude::Size<kpui::prelude::Px>,
        wakes_left: std::sync::atomic::AtomicUsize,
        wake_seen: std::sync::Arc<std::sync::atomic::AtomicBool>,
        drained_after_wake: std::sync::atomic::AtomicBool,
    }
    impl kpui::host::RuntimeHost for WakeTestHost {
        fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> {
            self.viewport
        }
        fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
            kpui::prelude::ScaleFactor::STANDARD_1X
        }
        fn present(&mut self, _: &kpui::prelude::FramePlan) -> Result<(), kpui::host::HostError> {
            Ok(())
        }
        fn capabilities(&self) -> kpui::host::HostCapabilities {
            kpui::host::HostCapabilities::default()
        }
        fn next_event(
            &mut self,
        ) -> Result<Option<kpui::platform::PlatformEvent>, kpui::host::HostError> {
            use std::sync::atomic::Ordering;
            if self.drained_after_wake.load(Ordering::Acquire)
                || self.wakes_left.load(Ordering::Acquire) == 0
            {
                return Ok(None);
            }
            self.wakes_left.fetch_sub(1, Ordering::AcqRel);
            if self.wake_seen.load(Ordering::Acquire) {
                self.drained_after_wake.store(true, Ordering::Release);
            } else {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Ok(Some(kpui::platform::PlatformEvent::WakeRequested))
        }
    }
    impl crate::fixture::host::HitTestHostExt for WakeTestHost {}

    fn assert_loading_to_loaded_invalidates_overlay(
        controller: Rc<RefCell<crate::workbench_app::controller::KodeWorkbench>>,
        nested: &std::path::Path,
    ) {
        let mut probe = WorkbenchState::new(controller, kpui::types::WindowId::INVALID);
        let (gen_id, _cancel) = probe
            .shell
            .breadcrumb_dropdown
            .begin_load(2, nested.to_path_buf());
        probe
            .shell
            .breadcrumb_dropdown
            .set_preselect_label(Some("demo.rs".to_owned()));
        let before = crate::workbench_app::messages::impact::ImpactSnapshot::capture(&probe);
        assert!(probe.shell.breadcrumb_dropdown.apply_load_result(
            gen_id,
            Ok(vec![
                BreadcrumbDropdownEntry {
                    label: "demo.rs".to_owned(),
                    path: nested.join("demo.rs"),
                    is_dir: false,
                    line: None,
                },
                BreadcrumbDropdownEntry {
                    label: "sibling.rs".to_owned(),
                    path: nested.join("sibling.rs"),
                    is_dir: false,
                    line: None,
                },
            ]),
        ));
        let after = crate::workbench_app::messages::impact::ImpactSnapshot::capture(&probe);
        assert!(
            crate::workbench_app::messages::impact::diff_impact_snapshots(&before, &after)
                .contains(crate::workbench_app::regions::RegionMask::OVERLAY),
            "loading -> loaded transition must invalidate REGION_OVERLAY"
        );
    }

    #[test]
    fn breadcrumb_click_wakes_invalidates_overlay_renders_rows_and_opens_sibling() {
        use kpui::prelude::{NodeKey, Px, Size, WindowId};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let dir = std::env::temp_dir().join(format!("kode-w31-bc-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("src").join("nested");
        std::fs::create_dir_all(&nested).unwrap_or_else(|e| panic!("mkdir: {e}"));
        std::fs::write(nested.join("demo.rs"), "pub fn a() -> i32 { 99 }\n")
            .unwrap_or_else(|e| panic!("write demo: {e}"));
        std::fs::write(nested.join("sibling.rs"), "pub fn b() -> i32 { 1 }\n")
            .unwrap_or_else(|e| panic!("write sibling: {e}"));

        let wake_seen = Arc::new(AtomicBool::new(false));
        let host = WakeTestHost {
            viewport: Size::new(Px(1280.0), Px(820.0)),
            wakes_left: AtomicUsize::new(80),
            wake_seen: Arc::clone(&wake_seen),
            drained_after_wake: AtomicBool::new(false),
        };
        let mut session = crate::fixture::create_workbench_runtime(
            &kode_core::WorkbenchSettings::default(),
            host,
            &dir,
            WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("init failed: {e}"));
        let wake = session
            .controller
            .borrow()
            .wake_handle()
            .unwrap_or_else(|| panic!("expected wake handle wired on workbench controller"));
        let wake_seen_bg = Arc::clone(&wake_seen);
        wake.attach_native_wake(move || wake_seen_bg.store(true, Ordering::Release));
        session
            .controller
            .borrow_mut()
            .open_file("src/nested/demo.rs")
            .unwrap_or_else(|e| panic!("open demo: {e}"));
        let _ = session.runtime.rebuild_frame();

        wake_seen.store(false, Ordering::Release);
        let _ = session.dispatch_message(
            crate::workbench_app::messages::WorkbenchMsg::Statusbar(
                super::StatusbarMsg::BreadcrumbClick(2),
            ),
        );
        let _ = session.runtime.run_until_close();
        assert!(
            wake_seen.load(Ordering::Acquire),
            "background breadcrumb worker must notify AsyncWakeHandle"
        );
        assert_loading_to_loaded_invalidates_overlay(session.controller.clone(), &nested);

        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let bc = &st.0.shell.breadcrumb_dropdown;
        let labels: Vec<&str> = bc.entries.iter().map(|e| e.label.as_str()).collect();
        assert!(bc.open && !bc.loading && bc.error.is_none());
        assert_eq!(labels, vec!["demo.rs", "sibling.rs"]);
        assert_eq!(bc.selected, 0, "demo.rs must be preselected");

        let slots = session
            .runtime
            .kernel()
            .committed_scope_slots(session.scopes.overlay)
            .unwrap_or_else(|| panic!("missing overlay scope slots"));
        let card = NodeKey::from_str("kode/overlay/breadcrumb_popup/card");
        assert!(slots.iter().any(|s| s.key == card));
        assert!(!slots.iter().any(|s| s.key == card.child(1)));
        assert!(slots.iter().any(|s| s.key == card.child(10)));
        assert!(slots.iter().any(|s| s.key == card.child(11)));

        let _ = session.dispatch_message(
            crate::workbench_app::messages::WorkbenchMsg::Statusbar(
                super::StatusbarMsg::BreadcrumbAccept(1),
            ),
        );
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        assert!(!st.0.shell.breadcrumb_dropdown.open);
        assert_eq!(
            st.0.controller.borrow().active_display_path().as_deref(),
            Some("src/nested/sibling.rs")
        );
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
