// @author kongweiguang
#![deny(unsafe_code)]

//! Section 7.1 deterministic regression tests for WP-C4 statusbar, breadcrumbs, and inline IME.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use kpui::platform::PlatformEvent;
use kpui::prelude::WindowId;
use kpui::types::ImeComposition;

use super::breadcrumbs::{
    BreadcrumbDropdownEntry, BreadcrumbDropdownState, CollapsedSegment,
    collapse_breadcrumb_segments, parse_breadcrumb_segments,
};
use crate::workbench_app::controller::fs_helpers::list_dir_entries_sync;
use super::types::{
    BreadcrumbSegment, LspBadgeState, SegmentKind, StatusSnapshot, compute_statusbar_layout,
};
use crate::workbench_app::input::ime::{
    ImeClauseKind, clear_ime_state, ime_preedit_spans, ime_should_consume_key, try_handle_ime_event,
};
use crate::workbench_app::shell_state::statusbar_prefs::DEFAULT_CODE_FONT_SIZE_PX;
use crate::workbench_app::shell_state::{
    SettingsState, StatusItemId, StatusbarVisibility, code_font_line_height_px,
    next_code_font_quick_cycle,
};

fn sample_snapshot(line: u64, col: u64, font_size: u8) -> StatusSnapshot {
    StatusSnapshot {
        errors: 0,
        warnings: 1,
        breadcrumbs: parse_breadcrumb_segments("apps/kode/src/workbench_app/emit/statusbar.rs", &[]),
        selection_summary: None,
        cursor_line: line,
        cursor_col: col,
        indent_label: "Spaces: 4".to_owned(),
        eol: "LF",
        encoding: "UTF-8",
        language: "Rust",
        code_font_size_px: font_size,
        lsp_state: LspBadgeState::Ready,
        notice: None,
        has_active_document: true,
    }
}

#[test]
fn status_item_enum_contains_zero_branch_worktree_or_dock_toggle_variants() {
    for item in StatusItemId::ALL {
        let lower = item.label().to_ascii_lowercase();
        assert!(!lower.contains("branch"), "forbidden branch item: {lower}");
        assert!(!lower.contains("worktree"), "forbidden worktree item: {lower}");
        assert!(!lower.contains("dock"), "forbidden dock toggle item: {lower}");
        assert!(!lower.contains("collapse"), "forbidden collapse item: {lower}");
    }
}

#[test]
fn cursor_movement_causes_zero_horizontal_jitter_across_all_right_pills() {
    let vis = StatusbarVisibility::all_visible();
    let baseline = compute_statusbar_layout(1280.0, vis, &sample_snapshot(1, 1, 16));
    for (line, col) in [(9, 9), (100, 50), (12_345, 88)] {
        let layout = compute_statusbar_layout(1280.0, vis, &sample_snapshot(line, col, 16));
        assert_eq!(layout.right_pills.len(), baseline.right_pills.len());
        for (a, b) in baseline.right_pills.iter().zip(layout.right_pills.iter()) {
            assert_eq!(a.item, b.item);
            assert!(
                (a.origin_x - b.origin_x).abs() < f32::EPSILON,
                "horizontal jitter detected on {:?}: {} vs {}",
                a.item,
                a.origin_x,
                b.origin_x
            );
        }
    }
}

#[test]
fn code_font_size_quick_cycle_and_line_height_presets_match_v5_spec() {
    let mut size = DEFAULT_CODE_FONT_SIZE_PX;
    assert_eq!(size, 13);
    assert_eq!(code_font_line_height_px(12), 16);
    assert_eq!(code_font_line_height_px(13), 16);
    assert_eq!(code_font_line_height_px(14), 18);
    assert_eq!(code_font_line_height_px(15), 20);
    assert_eq!(code_font_line_height_px(16), 22);

    let mut seen = Vec::new();
    for _ in 0..5 {
        size = next_code_font_quick_cycle(size);
        seen.push(size);
    }
    assert_eq!(seen, vec![14, 15, 16, 12, 13]);
}

#[test]
fn progressive_collapse_preserves_diagnostics_and_cursor_at_420px_and_persists_visibility() {
    let vis = StatusbarVisibility::all_visible();
    let narrow = compute_statusbar_layout(420.0, vis, &sample_snapshot(12, 4, 16));
    assert!(narrow.show_diagnostics);
    assert!(
        narrow
            .right_pills
            .iter()
            .any(|pill| pill.item == StatusItemId::CursorPos)
    );
    assert!(!narrow.dropped_items.is_empty());

    let mut hidden_vis = StatusbarVisibility::all_visible();
    assert!(!hidden_vis.toggle(StatusItemId::Eol));
    assert!(!hidden_vis.is_visible(StatusItemId::Eol));
    // Pinned items cannot be hidden.
    assert!(hidden_vis.toggle(StatusItemId::Diagnostics));
    assert!(hidden_vis.toggle(StatusItemId::CursorPos));

    let mut settings = SettingsState::default();
    let bits = hidden_vis.hidden_bits();
    settings
        .apply_jsonc_update("workbench.statusBar.hidden", &bits.to_string())
        .unwrap_or_else(|e| panic!("persist hidden bits failed: {e}"));
    let parsed = kode_core::workbench::JsoncParser
        .parse(&settings.jsonc_source)
        .unwrap_or_else(|e| panic!("parse jsonc failed: {e}"));
    let hydrated =
        crate::workbench_app::shell_state::statusbar_prefs::hydrate_statusbar_visibility(&parsed);
    assert!(!hydrated.is_visible(StatusItemId::Eol));
    assert!(hydrated.is_visible(StatusItemId::Encoding));
}

#[test]
fn breadcrumbs_collapse_middle_dirs_and_reject_stale_dir_gen_responses() {
    let symbols = vec![BreadcrumbSegment {
        label: "fn emit()".to_owned(),
        kind: SegmentKind::Symbol { line: 30, col: 1 },
        icon: kpui::prelude::IconId::File,
    }];
    let segments = parse_breadcrumb_segments("apps/kode/src/workbench_app/emit/statusbar.rs", &symbols);
    let collapsed = collapse_breadcrumb_segments(&segments, 180.0);
    assert!(
        collapsed
            .iter()
            .any(|entry| matches!(entry, CollapsedSegment::Ellipsis { .. }))
    );
    assert!(
        collapsed
            .iter()
            .any(|entry| matches!(entry, CollapsedSegment::Item { segment, .. } if segment.label == "statusbar.rs"))
    );
    assert!(
        collapsed
            .iter()
            .any(|entry| matches!(entry, CollapsedSegment::Item { segment, .. } if segment.label == "fn emit()"))
    );

    let mut dropdown = BreadcrumbDropdownState::default();
    let (gen_a, cancel_a) = dropdown.begin_load(0, PathBuf::from("dir_a"));
    let (gen_b, _cancel_b) = dropdown.begin_load(1, PathBuf::from("dir_b"));
    assert!(cancel_a.load(Ordering::Acquire));
    assert_ne!(gen_a, gen_b);

    let b_entries = vec![BreadcrumbDropdownEntry {
        label: "b.rs".to_owned(),
        path: PathBuf::from("dir_b/b.rs"),
        is_dir: false,
        line: None,
    }];
    assert!(dropdown.apply_load_result(gen_b, Ok(b_entries.clone())));
    let stale_a = vec![BreadcrumbDropdownEntry {
        label: "a.rs".to_owned(),
        path: PathBuf::from("dir_a/a.rs"),
        is_dir: false,
        line: None,
    }];
    assert!(!dropdown.apply_load_result(gen_a, Ok(stale_a)));
    assert_eq!(dropdown.entries, b_entries);

    let dir = std::env::temp_dir().join(format!("kode-c4-crumb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("z_dir"));
    let _ = std::fs::write(dir.join("a_file.rs"), "");
    let listed = list_dir_entries_sync(&dir, &AtomicBool::new(false))
        .unwrap_or_else(|e| panic!("list dir failed: {e}"));
    assert!(listed[0].is_dir);
    assert_eq!(listed[0].label, "z_dir");
    assert_eq!(listed[1].label, "a_file.rs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn inline_ime_composition_routes_clauses_blocks_shortcuts_and_keeps_undo_clean() {
    let dir = std::env::temp_dir().join(format!("kode-c4-ime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let controller = std::rc::Rc::new(std::cell::RefCell::new(
        crate::workbench_app::controller::KodeWorkbench::new(&dir)
            .unwrap_or_else(|e| panic!("workbench init failed: {e}")),
    ));
    let before_text = controller.borrow_mut().view().editor_lines;
    let mut state = crate::workbench_app::messages::WorkbenchState::new(
        std::rc::Rc::clone(&controller),
        WindowId::from_raw((1_u64 << 32) | 1),
    );
    let comp = ImeComposition::new(
        "nihao".to_owned(),
        2..5,
        vec![
            (0..2, ImeComposition::ATTR_CONVERTED),
            (2..5, ImeComposition::ATTR_TARGET_NOTCONVERTED),
        ],
    );
    let event = PlatformEvent::ImeCompositionUpdate {
        window: state.window_id,
        state: comp.clone(),
    };
    assert_eq!(try_handle_ime_event(&mut state, None, &event), Some(true));
    assert!(state.ime_composing);
    assert_eq!(state.ime_composition.as_ref(), Some(&comp));

    let spans = ime_preedit_spans(&comp);
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0].kind, ImeClauseKind::Converted);
    assert_eq!(spans[0].text, "ni");
    assert_eq!(spans[1].kind, ImeClauseKind::Target);
    assert_eq!(spans[1].text, "hao");

    // IME guard blocks Escape, Ctrl+Z, and Ctrl+S during active composition.
    assert!(ime_should_consume_key(&state, 0x1B, 0));
    assert!(ime_should_consume_key(&state, 0x5A, 2));
    assert!(ime_should_consume_key(&state, 0x53, 2));
    assert!(!ime_should_consume_key(&state, 0x41, 2));

    // Document bytes stay completely untouched during preedit updates.
    assert_eq!(controller.borrow_mut().view().editor_lines, before_text);
    assert!(!controller.borrow_mut().undo_active().unwrap_or(true));

    // Clearing on blur removes transient composition cleanly.
    clear_ime_state(&mut state, None);
    assert!(!state.ime_composing);
    assert_eq!(state.ime_composition, None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn statusbar_right_pills_sit_inside_700_to_1280_at_1280x820() {
    use kpui::prelude::{HeadlessHost, NodeKey, Px, Size, WindowId};

    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let session = crate::fixture::create_workbench_runtime(
        &settings,
        host,
        env!("CARGO_MANIFEST_DIR"),
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init failed: {e}"));
    let frame = session.runtime.frame_plan();
    assert_eq!((frame.viewport().width.0, frame.viewport().height.0), (1280, 820));

    // Regression guard: `Sizing::Percent(100.0)` previously stretched the bar to 128,000 px.
    let bar_quad = frame
        .quads()
        .iter()
        .find(|q| q.bounds[1] >= 793.0 && q.bounds[3] >= 25.0 && q.bounds[3] <= 27.0)
        .unwrap_or_else(|| panic!("missing 26px bottom statusbar quad"));
    assert!(
        bar_quad.bounds[2] > 1200.0 && bar_quad.bounds[2] <= 1280.5,
        "statusbar quad width out of viewport: {:?}",
        bar_quad.bounds
    );

    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scope)
        .unwrap_or_else(|| panic!("missing root scope slots"));
    let state = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state read failed: {e}"));
    let scopes = [session.scope];
    let palette = state.0.shell.theme.palette();
    let input = kpui::runtime::CommittedFrameInput::new(
        session.runtime.kernel(),
        &scopes,
        session.runtime.style_table(),
        &palette,
        Size::new(Px(1280.0), Px(820.0)),
        kpui::prelude::ScaleFactor::STANDARD_1X,
    );
    let mut pipeline = kpui::runtime::FramePipeline::default();
    let snapshot = pipeline
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot failed: {e}"));
    let root = NodeKey::from_str("kode/statusbar");
    assert_statusbar_rect(&session, slots, &snapshot, root.child(4), "right_group");
    for item in [
        StatusItemId::CodeFontSize,
        StatusItemId::Language,
        StatusItemId::Encoding,
        StatusItemId::Eol,
        StatusItemId::Indent,
        StatusItemId::CursorPos,
    ] {
        assert_statusbar_rect(
            &session,
            slots,
            &snapshot,
            root.child(10 + item as u64),
            item.label(),
        );
    }
}

fn assert_statusbar_rect(
    session: &crate::fixture::WorkbenchSession<kpui::prelude::HeadlessHost>,
    slots: &[kpui::prelude::Slot],
    snapshot: &kpui::runtime::DerivedFrameSnapshot,
    target: kpui::prelude::NodeKey,
    label: &str,
) {
    let slot_idx = slots
        .iter()
        .position(|s| s.key == target)
        .unwrap_or_else(|| panic!("missing statusbar slot {label}"));
    let node_id = session
        .runtime
        .kernel()
        .committed_scope_node_id(session.scope, slot_idx)
        .unwrap_or_else(|| panic!("missing node id for {label}"));
    let rect = snapshot
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == node_id)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("missing snapped bounds for {label}"));
    assert!(
        rect.origin.x.0 >= 700
            && rect.origin.x.0 + rect.size.width.0 <= 1280
            && rect.origin.y.0 >= 794
            && rect.origin.y.0 + rect.size.height.0 <= 820
            && rect.size.width.0 > 0
            && rect.size.height.0 > 0,
        "{label} out of [700..1280, 794..820]: {rect:?}"
    );
}

#[test]
fn layout_geometry_420x300_stays_strictly_in_bounds() {
    use crate::workbench_app::geometry::{GeometryInput, LayoutGeometry};
    use crate::workbench_app::layout_prefs::PersistedLayoutPrefs;
    use kpui::prelude::{Px, Size};

    let geom = LayoutGeometry::compute(
        Size::new(Px(420.0), Px(300.0)),
        &PersistedLayoutPrefs::default(),
        GeometryInput::default(),
    );
    let close = geom.window_controls[2];
    assert!(close.origin.x.0 >= 0.0 && close.origin.x.0 + close.size.width.0 <= 420.0);
    assert!(geom.right_stripe.origin.x.0 + geom.right_stripe.size.width.0 <= 420.0);
    assert!(geom.status_bar.origin.y.0 + geom.status_bar.size.height.0 <= 300.0);
    assert!(geom.editor_area.size.width.0 > 0.0 && geom.editor_area.size.height.0 > 0.0);
}

#[test]
fn explorer_collapsed_dir_shows_dirty_dot_from_commit_folders() {
    use crate::workbench_app::emit::project::explorer::dir_has_dirty_git_entry;
    use kode_git::FolderStateSummary;
    use std::collections::BTreeMap;

    let mut folders = BTreeMap::new();
    folders.insert("src".to_owned(), FolderStateSummary::default());
    assert!(dir_has_dirty_git_entry(&folders, &[], "src"));
    assert!(!dir_has_dirty_git_entry(&folders, &[], "docs"));
    assert!(!dir_has_dirty_git_entry(&folders, &[], "src2"));
}

#[test]
fn toasts_anchor_pins_notices_to_bottom_right_above_statusbar() {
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
    // Fire a real theme-preset switch to bridge a Notice toast into `NotificationStore`.
    let _ = session.dispatch_message(
        crate::workbench_app::messages::WorkbenchMsg::SettingsH3(
            crate::workbench_app::messages::settings_h3::SettingsH3Action::SetThemePreset(1)
                .encode(),
        ),
    );
    let _ = session.runtime.rebuild_frame();
    let slots = session
        .runtime
        .kernel()
        .committed_scope_slots(session.scope)
        .unwrap_or_else(|| panic!("missing slots"));
    let toast_root = NodeKey::from_str("kode/overlay/toasts");
    let root_slot = slots
        .iter()
        .find(|s| s.key == toast_root)
        .unwrap_or_else(|| panic!("missing toast root slot"));
    let ov = session
        .runtime
        .kernel()
        .committed_layout_override(session.scope, kpui::types::LocalNodeKey::semantic(toast_root))
        .unwrap_or_else(|| panic!("expected overlay override on toast root"));
    assert!(ov.is_overlay(), "toast stack must hoist above editor/modal overlays");
    let expected_x = 1280.0 - crate::workbench_app::chrome::tokens::TOAST_WIDTH_PX - 12.0;
    assert!((ov.offset_x_px() - expected_x).abs() < 1.0, "x={}", ov.offset_x_px());
    assert!(ov.offset_y_px() > 500.0, "toast stack must stay bottom-right: y={}", ov.offset_y_px());
    assert!((ov.width_px() - crate::workbench_app::chrome::tokens::TOAST_WIDTH_PX).abs() < 1.0);
    let _ = root_slot;
}

#[test]
fn wp_p6_set_eol_and_encoding_update_active_buffer_and_statusbar_readout() {
    use super::actions::StatusbarMsg;
    use crate::workbench_app::messages::WorkbenchMsg;
    use kode_buffer::{LineEnding, TextEncoding};
    use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

    let dir = std::env::temp_dir().join(format!("kode-p6-eol-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
    let _ = std::fs::write(dir.join("sample.rs"), "fn main() {}\n");
    let settings = kode_core::WorkbenchSettings::new().with_font_size_px(16.0);
    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let mut session = crate::fixture::create_workbench_runtime(
        &settings,
        host,
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("init failed: {e}"));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let _ = st.0.controller.borrow_mut().open_file("sample.rs").unwrap_or_else(|e| panic!("open: {e}"));
        assert_eq!(st.0.controller.borrow_mut().view().eol, "LF");
    }

    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetEol(1)));
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetEncoding(1)));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        let mut c = st.0.controller.borrow_mut();
        let (eol, enc) = {
            let buf = c.active_buffer().unwrap_or_else(|| panic!("missing active buffer"));
            (buf.metadata().line_ending(), buf.metadata().encoding())
        };
        assert_eq!(eol, LineEnding::CrLf);
        assert_eq!(enc, TextEncoding::Utf16Le);
        let view = c.view();
        assert_eq!((view.eol, view.encoding), ("CRLF", "UTF-16 LE"));
    }

    // Unsupported encoding index must emit an honest notice without mutating the buffer.
    let _ = session.dispatch_message(WorkbenchMsg::Statusbar(StatusbarMsg::SetEncoding(99)));
    {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
        assert_eq!(st.0.controller.borrow_mut().view().encoding, "UTF-16 LE");
        let expected = crate::workbench_app::i18n::tr_args(
            "statusbar-encoding-switch-unsupported",
            &[("label", kode_core::i18n::ArgValue::Str("unknown"))],
        );
        assert_eq!(st.0.shell.notice.as_deref(), Some(expected.as_str()));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cursor_selection_count_formats_bilingually_and_preserves_full_breadcrumb() {
    use kode_core::i18n::{ArgValue, EvalContext, LocaleId, format_message, load_embedded_locale};
    let en = load_embedded_locale(LocaleId::EnUs).unwrap_or_else(|e| panic!("en-US: {e:?}"));
    let zh = load_embedded_locale(LocaleId::ZhCn).unwrap_or_else(|e| panic!("zh-CN: {e:?}"));
    let args = [("line", ArgValue::Int(4)), ("col", ArgValue::Int(12)), ("count", ArgValue::Int(7))];
    let ctx_en = EvalContext { locale: LocaleId::EnUs, args: &args, platform: "windows", primary: &en, fallback: &en, debug_missing: false };
    let ctx_zh = EvalContext { locale: LocaleId::ZhCn, args: &args, platform: "windows", primary: &zh, fallback: &en, debug_missing: false };
    assert_eq!(format_message(&ctx_en, "statusbar-cursor-pos-selected"), "Ln 4, Col 12 (7 selected)");
    assert_eq!(format_message(&ctx_zh, "statusbar-cursor-pos-selected"), "行 4, 列 12 (已选 7 个字符)");

    let full = "crates/very_long_pkg_name/src/sub_a/sub_b/sub_c/extremely_nested_file.rs";
    let segs = parse_breadcrumb_segments(full, &[]);
    assert_eq!(segs.len(), 7);
    assert_eq!(segs[0].label, "crates");
    assert_eq!(segs[6].label, "extremely_nested_file.rs");
}
