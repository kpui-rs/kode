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

use kpui::prelude::SlotWriter;

pub(crate) use self::common::RenderContext;
use self::common::key;
pub(crate) use self::editor::{EditorHighlightStyles, editor_columns_for};
#[cfg(test)]
pub(crate) use self::editor::{
    clip_line_window, fit_tab_label_chars, resolve_line_scroll_col, visible_tab_window,
};
use crate::workbench_app::shell_state::DrawerMode;

/// Emits the complete shell from one bounded controller snapshot.
pub(crate) fn emit_workbench(writer: &mut SlotWriter, context: RenderContext<'_>) {
    let styles = &context.styles.shell;
    writer.container(key("kode/root-stack"), styles.frame.root_stack, |writer| {
        writer.container(key("kode/root"), styles.frame.root, |writer| {
            topbar::emit(writer, &context);
            writer.container(key("kode/body"), styles.frame.body, |writer| {
                stripes::emit_left(writer, &context);
                writer.container(key("kode/workbench"), styles.frame.workbench, |writer| {
                    // Always emit the upper row so shrinking height never hides the center editor.
                    writer.container(key("kode/upper-row"), styles.editor.area, |writer| {
                        project::emit_left(writer, &context);
                        editor::emit(writer, &context);
                        project::emit_right(writer, &context);
                    });
                    if context.drawer != DrawerMode::Hidden {
                        if context.drawer == DrawerMode::Split {
                            let splitter =
                                crate::workbench_app::input::splitters::SplitterId::BottomDrawer;
                            let h_node = splitter.key();
                            writer.begin_container(
                                h_node,
                                context.styles.splitters.horizontal_hit,
                            );
                            project::bind_splitter_events(writer, &context, splitter);
                            writer.begin_container(
                                h_node.child(1),
                                context.styles.splitters.horizontal_line,
                            );
                            writer.end();
                            writer.end();
                        }
                        bottom::emit(writer, &context);
                    }
                });
                stripes::emit_right(writer, &context);
            });
            statusbar::emit(writer, &context);
        });
        overlays::emit(writer, &context);
    });
}
