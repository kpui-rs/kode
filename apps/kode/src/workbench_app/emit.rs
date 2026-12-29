// @author kongweiguang

//! Native v7 workbench composition with independent docks and stacked native overlays.

pub(crate) mod bottom;
mod common;
pub(crate) mod diff;
pub(crate) mod editor;
pub(crate) mod overlays;
mod preview;
pub(crate) mod project;
pub(crate) mod scrollbar;
pub(crate) mod statusbar;
pub(crate) mod stripes;
mod topbar;
pub(crate) mod topbar_menu;

use kpui::prelude::SlotWriter;

pub(crate) use self::common::RenderContext;
use self::common::key;
pub(crate) use self::editor::{EditorHighlightStyles, editor_columns_for};
#[cfg(test)]
pub(crate) use self::editor::{
    clip_line_window, fit_tab_label_chars, resolve_line_scroll_col, visible_tab_window,
};
use crate::workbench_app::regions::RegionScopes;
use crate::workbench_app::shell_state::{DrawerMode, SideDockVisibility};

/// Emits the outer shell inside `REGION_ROOT`, mounting all seven child scopes in `LayoutForest`.
///
/// Splitters and persisted `LayoutOverride` dimensions live directly on the mount host slots so
/// dragging any splitter re-emits only `REGION_ROOT` with zero child region emits.
pub(crate) fn emit_root_shell(
    writer: &mut SlotWriter,
    context: RenderContext<'_>,
    scopes: RegionScopes,
) {
    let styles = &context.styles.shell;
    let mounts = &styles.frame.mounts;
    let vis = SideDockVisibility {
        left: context.left_visible,
        right: context.right_visible,
    };
    let full_bottom = context.drawer == DrawerMode::FullBody;
    writer.container(key("kode/root-stack"), styles.frame.root_stack, |writer| {
        writer.container(key("kode/root"), styles.frame.root, |writer| {
            writer.sub_scope_styled(key("kode/mount/topbar"), mounts.topbar, scopes.topbar);
            writer.container(key("kode/body"), styles.frame.body, |writer| {
                stripes::emit_left(writer, &context);
                writer.container(key("kode/workbench"), styles.frame.workbench, |writer| {
                    let upper_style = if full_bottom {
                        mounts.hidden
                    } else {
                        styles.editor.area
                    };
                    writer.container(key("kode/upper-row"), upper_style, |writer| {
                        emit_left_mount(writer, &context, scopes, vis, full_bottom);
                        let editor_style = if full_bottom {
                            mounts.hidden
                        } else {
                            mounts.editor
                        };
                        writer.sub_scope_styled(
                            key("kode/mount/editor"),
                            editor_style,
                            scopes.editor,
                        );
                        emit_right_mount(writer, &context, scopes, vis, full_bottom);
                    });
                    emit_bottom_mount(writer, &context, scopes);
                });
                stripes::emit_right(writer, &context);
            });
            writer.sub_scope_styled(key("kode/mount/status"), mounts.status, scopes.status);
        });
        writer.sub_scope_styled(key("kode/mount/overlay"), mounts.overlay, scopes.overlay);
    });
}

/// Mounts `REGION_LEFT` with persisted width override and vertical splitter when visible.
fn emit_left_mount(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    scopes: RegionScopes,
    vis: SideDockVisibility,
    full_bottom: bool,
) {
    let mounts = &context.styles.shell.frame.mounts;
    if context.left_visible && !full_bottom {
        let eff_w = context.w10.map_or(
            crate::workbench_app::geometry::LEFT_DOCK,
            |w10| w10.layout_prefs.effective_left_width(context.viewport.width.0, vis),
        );
        writer.sub_scope_styled(key("kode/mount/left"), mounts.left, scopes.left);
        if let Some(ov) = crate::workbench_app::input::splitters::layout_override_fixed_w(eff_w) {
            writer.set_layout_override(ov);
        }
        project::emit_vertical_splitter(
            writer,
            context,
            crate::workbench_app::input::splitters::SplitterId::LeftDock,
        );
    } else {
        writer.sub_scope_styled(key("kode/mount/left"), mounts.hidden, scopes.left);
    }
}

/// Mounts `REGION_RIGHT` with vertical splitter and persisted width override when visible.
fn emit_right_mount(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    scopes: RegionScopes,
    vis: SideDockVisibility,
    full_bottom: bool,
) {
    let mounts = &context.styles.shell.frame.mounts;
    if context.right_visible && !full_bottom {
        project::emit_vertical_splitter(
            writer,
            context,
            crate::workbench_app::input::splitters::SplitterId::RightDock,
        );
        let eff_w = context.w10.map_or(
            crate::workbench_app::geometry::RIGHT_DOCK,
            |w10| w10.layout_prefs.effective_right_width(context.viewport.width.0, vis),
        );
        writer.sub_scope_styled(key("kode/mount/right"), mounts.right, scopes.right);
        if let Some(ov) = crate::workbench_app::input::splitters::layout_override_fixed_w(eff_w) {
            writer.set_layout_override(ov);
        }
    } else {
        writer.sub_scope_styled(key("kode/mount/right"), mounts.hidden, scopes.right);
    }
}

/// Mounts `REGION_BOTTOM` in `Split`, `FullBody`, or collapsed `Hidden` mode.
fn emit_bottom_mount(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    scopes: RegionScopes,
) {
    let mounts = &context.styles.shell.frame.mounts;
    match context.drawer {
        DrawerMode::Hidden => {
            writer.sub_scope_styled(key("kode/mount/bottom"), mounts.hidden, scopes.bottom);
        }
        DrawerMode::Split => {
            let splitter = crate::workbench_app::input::splitters::SplitterId::BottomDrawer;
            let h_node = splitter.key();
            writer.begin_container(h_node, context.styles.splitters.horizontal_hit);
            project::bind_splitter_events(writer, context, splitter);
            writer.begin_container(h_node.child(1), context.styles.splitters.horizontal_line);
            writer.end();
            writer.end();
            let eff_h = context.w10.map_or(
                crate::workbench_app::geometry::TERMINAL_DEFAULT,
                |w10| {
                    w10.layout_prefs
                        .effective_bottom_height(context.viewport.height.0, context.diff_toolbar)
                },
            );
            writer.sub_scope_styled(key("kode/mount/bottom"), mounts.bottom_split, scopes.bottom);
            if let Some(ov) = crate::workbench_app::input::splitters::layout_override_fixed_h(eff_h)
            {
                writer.set_layout_override(ov);
            }
        }
        DrawerMode::FullBody => {
            writer.sub_scope_styled(key("kode/mount/bottom"), mounts.bottom_full, scopes.bottom);
        }
    }
}

/// Emits the topbar region inside `REGION_TOPBAR`.
pub(crate) fn emit_topbar_region(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    topbar::emit(writer, context);
}

/// Emits the statusbar region inside `REGION_STATUS`.
pub(crate) fn emit_status_region(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    statusbar::emit(writer, context);
}
