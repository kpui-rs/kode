// @author kongweiguang
#![deny(unsafe_code)]

//! Layout geometry regression tests ensuring the Problems filter toolbar stays flush at the top
//! of the panel body with zero vertical dead gap in both empty and multi-file grouped states.

use kpui::kernel::{Kernel, Registry, SlotWriter};
use kpui::prelude::{
    ColorVal, DisplayMode, Edges, HeadlessHost, LayoutOverride, LayoutOverrideFlags, LayoutStyle,
    NodeId, NodeKey, PaintStyle, Palette, Px, ScaleFactor, Size, Sizing, StyleEntry, StyleId,
    StyleTable, WindowId,
};
use kpui::runtime::{CommittedFrameInput, DerivedFrameSnapshot, FramePipeline};
use kpui::style::{AlignItems, JustifyContent, Overflow, OverflowAxes, ScrollGutterPolicy};
use kpui::types::Color;

use super::render::TOOLBAR_HEIGHT_PX;
use crate::workbench_app::chrome::tokens::TREE_ROW;
use crate::workbench_app::chrome::{column, fixed, grow_min_zero, no_padding, row};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::shell_state::PanelId;
use crate::workbench_app::theme::DARK;

/// Minimal style bundle mirroring the exact production layout styles used by `emit/bottom/problems`.
struct ProblemsLayoutStyles {
    dock_body: StyleId,
    toolbar: StyleId,
    divider_h: StyleId,
    scroll: StyleId,
    content: StyleId,
    tree_row: StyleId,
    chip_row: StyleId,
    chip: StyleId,
    spacer: StyleId,
    text: StyleId,
}

fn register_toolbar_style(table: &mut StyleTable, simulate_topbar_group_bug: bool) -> StyleId {
    let layout = if simulate_topbar_group_bug {
        row(Sizing::FitContent, grow_min_zero(), no_padding(), AlignItems::Center).with_gap(Px(4.0))
    } else {
        row(
            grow_min_zero(),
            fixed(36.0),
            Edges::new(Px(0.0), Px(10.0), Px(0.0), Px(8.0)),
            AlignItems::Center,
        )
        .with_gap(Px(6.0))
        .with_overflow(OverflowAxes::all(Overflow::Clip))
    };
    table
        .intern(StyleEntry::new().with_layout(layout))
        .unwrap_or_else(|e| panic!("toolbar style intern failed: {e}"))
}

fn register_mirror_styles(toolbar_uses_topbar_group: bool) -> (StyleTable, ProblemsLayoutStyles) {
    let mut table = StyleTable::new();
    let toolbar = register_toolbar_style(&mut table, toolbar_uses_topbar_group);
    let mut reg = |entry: StyleEntry| -> StyleId {
        table
            .intern(entry)
            .unwrap_or_else(|e| panic!("style intern failed: {e}"))
    };
    let dock_body = reg(StyleEntry::new().with_layout(
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch)
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
    ));
    let divider_h = reg(StyleEntry::new().with_layout(row(
        grow_min_zero(),
        fixed(1.0),
        no_padding(),
        AlignItems::Stretch,
    )));
    let scroll = reg(StyleEntry::new().with_layout(
        column(grow_min_zero(), grow_min_zero(), no_padding(), AlignItems::Stretch)
            .with_display(DisplayMode::Scroll)
            .with_scroll_gutter(ScrollGutterPolicy::Overlay)
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
    ));
    let content = reg(StyleEntry::new().with_layout(
        column(
            grow_min_zero(),
            Sizing::FitContent,
            Edges::new(Px(6.0), Px(10.0), Px(6.0), Px(10.0)),
            AlignItems::Stretch,
        )
        .with_gap(Px(4.0)),
    ));
    let (tree_row, chip_row, chip, spacer, text) = register_item_styles(&mut table);
    (
        table,
        ProblemsLayoutStyles {
            dock_body,
            toolbar,
            divider_h,
            scroll,
            content,
            tree_row,
            chip_row,
            chip,
            spacer,
            text,
        },
    )
}

fn register_item_styles(table: &mut StyleTable) -> (StyleId, StyleId, StyleId, StyleId, StyleId) {
    let mut reg = |entry: StyleEntry| -> StyleId {
        table
            .intern(entry)
            .unwrap_or_else(|e| panic!("style intern failed: {e}"))
    };
    let tree_row = reg(StyleEntry::new().with_layout(
        row(
            grow_min_zero(),
            fixed(TREE_ROW),
            Edges::new(Px(0.0), Px(6.0), Px(0.0), Px(6.0)),
            AlignItems::Center,
        )
        .with_gap(Px(6.0)),
    ));
    let chip_row = reg(StyleEntry::new().with_layout(
        row(
            Sizing::FitContent,
            Sizing::FitContent,
            no_padding(),
            AlignItems::Center,
        )
        .with_gap(Px(4.0))
        .with_justify_content(JustifyContent::Start),
    ));
    let chip = reg(StyleEntry::new().with_layout(row(
        fixed(72.0),
        fixed(24.0),
        no_padding(),
        AlignItems::Center,
    )));
    let spacer = reg(StyleEntry::new().with_layout(LayoutStyle::new().with_width(grow_min_zero())));
    let text = reg(StyleEntry::new()
        .with_layout(LayoutStyle::new().with_width(Sizing::FitContent).with_height(fixed(16.0)))
        .with_paint(
            PaintStyle::new()
                .with_foreground(ColorVal::literal(Color::WHITE))
                .with_font_size(Px(12.0)),
        ));
    (tree_row, chip_row, chip, spacer, text)
}

struct ProjectedProblemsLayout {
    snapshot: DerivedFrameSnapshot,
    panel_body: NodeId,
    filter_toolbar: NodeId,
    divider: NodeId,
    content_area: NodeId,
    empty_text: Option<NodeId>,
    rows: Vec<NodeId>,
}

fn emit_mirror_toolbar(
    writer: &mut SlotWriter,
    node: NodeKey,
    st: &ProblemsLayoutStyles,
    next_slot: &mut usize,
    simulate_topbar_group_bug: bool,
) -> usize {
    let toolbar_slot = *next_slot;
    writer.begin_container(node, st.toolbar);
    *next_slot += 1;
    if !simulate_topbar_group_bug {
        let ov = LayoutOverride::new_checked(
            0.0,
            TOOLBAR_HEIGHT_PX,
            0.0,
            0.0,
            LayoutOverrideFlags::FIXED_H,
        )
        .unwrap_or_else(|e| panic!("override failed: {e}"));
        writer.set_layout_override(ov);
    }
    writer.begin_container(node.child(1), st.chip_row);
    *next_slot += 1;
    for idx in 0_u64..3 {
        writer.begin_container(node.child(1).child(idx + 1), st.chip);
        *next_slot += 1;
        writer.end();
    }
    writer.end();
    writer.begin_container(node.child(2), st.spacer);
    *next_slot += 1;
    writer.end();
    writer.end();
    toolbar_slot
}

fn emit_mirror_rows(
    writer: &mut SlotWriter,
    content_node: NodeKey,
    st: &ProblemsLayoutStyles,
    grouped_rows: &[(&str, usize)],
    next_slot: &mut usize,
) -> (Option<usize>, Vec<usize>) {
    if grouped_rows.is_empty() {
        let slot = *next_slot;
        writer.text_styled(content_node.child(1), st.text, "No errors or warnings in current file");
        *next_slot += 1;
        return (Some(slot), Vec::new());
    }
    let mut row_slots = Vec::new();
    let mut row_idx = 0_u64;
    for (file_label, diag_count) in grouped_rows {
        row_slots.push(*next_slot);
        writer.begin_container(content_node.child(100 + row_idx), st.tree_row);
        *next_slot += 1;
        writer.text_styled(content_node.child(100 + row_idx).child(1), st.text, file_label);
        *next_slot += 1;
        writer.end();
        row_idx += 1;
        for diag_idx in 0..*diag_count {
            row_slots.push(*next_slot);
            writer.begin_container(content_node.child(100 + row_idx), st.tree_row);
            *next_slot += 1;
            writer.text_styled(
                content_node.child(100 + row_idx).child(1),
                st.text,
                &format!("diag {diag_idx}"),
            );
            *next_slot += 1;
            writer.end();
            row_idx += 1;
        }
    }
    (None, row_slots)
}

fn project_problems_layout(
    grouped_rows: &[(&str, usize)],
    simulate_topbar_group_bug: bool,
) -> ProjectedProblemsLayout {
    let (styles, st) = register_mirror_styles(simulate_topbar_group_bug);
    let mut kernel = Kernel::new();
    let registry = Registry::new();
    let scope = kernel
        .create_scope_for_registry(Some(registry.registry_id()))
        .unwrap_or_else(|e| panic!("scope failed: {e:?}"));
    let mut writer = SlotWriter::for_registry(registry.registry_id());
    let root = NodeKey::from_str("kode/bottom/problems");
    let mut next_slot = 0_usize;
    let body_slot = next_slot;
    writer.begin_container(root, st.dock_body);
    next_slot += 1;
    let toolbar_slot = emit_mirror_toolbar(
        &mut writer,
        root.child(1),
        &st,
        &mut next_slot,
        simulate_topbar_group_bug,
    );
    let divider_slot = next_slot;
    writer.begin_container(root.child(3), st.divider_h);
    next_slot += 1;
    writer.end();
    let scroll_node = root.child(2);
    let scroll_slot = next_slot;
    writer.begin_container(scroll_node, st.scroll);
    next_slot += 1;
    writer.begin_container(scroll_node.child(1), st.content);
    next_slot += 1;
    let (empty_slot, row_slots) =
        emit_mirror_rows(&mut writer, scroll_node.child(1), &st, grouped_rows, &mut next_slot);
    writer.end();
    writer.end();
    writer.end();
    kernel
        .reconcile(scope, writer.finish().unwrap_or_else(|e| panic!("finish failed: {e}")))
        .unwrap_or_else(|e| panic!("reconcile failed: {e:?}"));
    let node_at = |slot: usize| -> NodeId {
        kernel
            .committed_scope_node_id(scope, slot)
            .unwrap_or_else(|| panic!("missing committed node at slot {slot}"))
    };
    let palette = Palette::dark_default();
    let scopes = [scope];
    let input = CommittedFrameInput::new(
        &kernel,
        &scopes,
        &styles,
        &palette,
        Size::new(Px(1200.0), Px(220.0)),
        ScaleFactor::STANDARD_1X,
    )
    .with_tile_columns(1);
    let snapshot = FramePipeline::default()
        .project_snapshot(&input)
        .unwrap_or_else(|e| panic!("project_snapshot failed: {e}"));
    ProjectedProblemsLayout {
        snapshot,
        panel_body: node_at(body_slot),
        filter_toolbar: node_at(toolbar_slot),
        divider: node_at(divider_slot),
        content_area: node_at(scroll_slot),
        empty_text: empty_slot.map(node_at),
        rows: row_slots.into_iter().map(node_at).collect(),
    }
}

fn bounds_of(snapshot: &DerivedFrameSnapshot, node: NodeId) -> [f32; 4] {
    snapshot
        .snapped_bounds()
        .iter()
        .find(|(id, _)| *id == node)
        .map(|(_, rect)| {
            [
                rect.origin.x.0 as f32,
                rect.origin.y.0 as f32,
                rect.size.width.0 as f32,
                rect.size.height.0 as f32,
            ]
        })
        .unwrap_or_else(|| panic!("missing snapped bounds for node {node:?}"))
}

#[test]
fn problems_layout_snapshot_empty_state_keeps_toolbar_flush_at_top() {
    let layout = project_problems_layout(&[], false);
    let body = bounds_of(&layout.snapshot, layout.panel_body);
    let toolbar = bounds_of(&layout.snapshot, layout.filter_toolbar);
    let divider = bounds_of(&layout.snapshot, layout.divider);
    let content = bounds_of(&layout.snapshot, layout.content_area);
    let empty = bounds_of(
        &layout.snapshot,
        layout.empty_text.unwrap_or_else(|| panic!("expected empty node")),
    );

    assert!(
        toolbar[1] <= body[1] + 8.0,
        "toolbar must sit flush at top of panel body (body.top={}, toolbar.top={})",
        body[1],
        toolbar[1]
    );
    assert!(
        toolbar[3] <= 38.0,
        "toolbar height must remain compact (toolbar.height={})",
        toolbar[3]
    );
    assert!(
        (toolbar[3] - TOOLBAR_HEIGHT_PX).abs() <= 1.0,
        "expected fixed {TOOLBAR_HEIGHT_PX}px toolbar, got {}",
        toolbar[3]
    );
    assert!(
        (divider[1] - (toolbar[1] + toolbar[3])).abs() <= 1.0 && (divider[3] - 1.0).abs() <= 0.5,
        "expected 1px divider immediately below toolbar: toolbar={toolbar:?}, divider={divider:?}"
    );
    assert!(
        content[1] <= toolbar[1] + toolbar[3] + 8.0,
        "content area must start immediately below toolbar (toolbar.bottom={}, content.top={})",
        toolbar[1] + toolbar[3],
        content[1]
    );
    assert!(
        empty[1] <= content[1] + 16.0,
        "empty state must not be squished onto the bottom edge (content.top={}, empty.top={})",
        content[1],
        empty[1]
    );
}

#[test]
fn problems_layout_snapshot_stacks_grouped_files_and_diagnostics_without_overlap() {
    let layout = project_problems_layout(&[("src/alpha.rs", 2), ("src/beta.rs", 1)], false);
    let body = bounds_of(&layout.snapshot, layout.panel_body);
    let toolbar = bounds_of(&layout.snapshot, layout.filter_toolbar);
    let content = bounds_of(&layout.snapshot, layout.content_area);

    assert!(toolbar[1] <= body[1] + 8.0);
    assert!(toolbar[3] <= 38.0);
    assert!(content[1] <= toolbar[1] + toolbar[3] + 8.0);
    assert_eq!(layout.rows.len(), 5, "2 file headers + 3 diagnostic rows");

    let mut prev_bottom = content[1];
    for (idx, row_id) in layout.rows.iter().enumerate() {
        let row = bounds_of(&layout.snapshot, *row_id);
        assert!(
            row[1] >= prev_bottom - 0.5,
            "row {idx} overlaps predecessor: prev_bottom={prev_bottom}, row={row:?}"
        );
        assert!(
            row[1] + row[3] <= content[1] + content[3] + 0.5,
            "row {idx} clips outside content area: content={content:?}, row={row:?}"
        );
        prev_bottom = row[1] + row[3];
    }
}

#[test]
fn problems_layout_snapshot_detects_topbar_group_flex_grow_regression() {
    let broken = project_problems_layout(&[], true);
    let toolbar = bounds_of(&broken.snapshot, broken.filter_toolbar);
    assert!(
        toolbar[3] > 100.0,
        "regression guard: frame.topbar_group height grow_min_zero expands toolbar (got {})",
        toolbar[3]
    );
}

#[test]
fn real_workbench_problems_panel_renders_compact_top_toolbar_without_dead_gap() {
    let dir = std::env::temp_dir().join(format!("kode-w38b-problems-geom-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("main.rs"), "fn main() {}\n");

    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime init failed: {e}"));

    session
        .dispatch_message(WorkbenchMsg::ToggleBottomPanel(PanelId::Problems))
        .unwrap_or_else(|e| panic!("open problems failed: {e}"));
    session
        .dispatch_message(WorkbenchMsg::ProblemsCurrent)
        .unwrap_or_else(|e| panic!("select current file scope failed: {e}"));
    let plan = session
        .runtime
        .rebuild_frame()
        .unwrap_or_else(|e| panic!("rebuild failed: {e}"));

    let quads = plan.quads();
    let dock_header = quads
        .iter()
        .find(|q| {
            q.bg_color_a == DARK.dock.0
                && q.bounds[2] > 600.0
                && (q.bounds[3] - 30.0).abs() <= 1.5
                && q.bounds[1] > 400.0
        })
        .unwrap_or_else(|| panic!("expected bottom dock 30px header quad"));
    let body_top = dock_header.bounds[1] + dock_header.bounds[3];
    let chip_bg = kpui::kit::with_alpha(DARK.accent, 0.14).0;
    let chips: Vec<_> = quads
        .iter()
        .filter(|q| {
            q.bg_color_a == chip_bg
                && q.bounds[1] >= body_top - 1.0
                && q.bounds[1] < 800.0
                && (q.bounds[3] - 24.0).abs() <= 1.5
        })
        .collect();
    assert_eq!(
        chips.len(),
        3,
        "expected exactly 3 active severity chips (no duplicated scope buttons in bottom dock)"
    );
    for chip in chips {
        assert!(
            chip.bounds[1] <= body_top + 10.0,
            "chip must be flush near top of Problems body (body_top={body_top}, chip={:?})",
            chip.bounds
        );
        assert!(
            chip.bounds[1] + chip.bounds[3] <= body_top + 38.0,
            "chip must fit inside compact <=38px toolbar (body_top={body_top}, chip={:?})",
            chip.bounds
        );
    }
    let toolbar_divider = quads.iter().any(|q| {
        q.bg_color_a == DARK.divider.0
            && q.bounds[2] > 600.0
            && (q.bounds[3] - 1.0).abs() <= 0.5
            && q.bounds[1] >= body_top + 28.0
            && q.bounds[1] <= body_top + 38.0
    });
    assert!(
        toolbar_divider,
        "expected 1px toolbar bottom divider within 38px of body_top={body_top}"
    );

    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
