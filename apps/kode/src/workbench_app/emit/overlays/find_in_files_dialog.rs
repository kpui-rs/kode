// @author kongweiguang
#![deny(unsafe_code)]

//! IDEA-style floating `Find in Files` dialog geometry, `.kode-search` virtual tab builder,
//! and zero-I/O preview emitter.

use kode_core::search::{
    BROWSE_DELAY_MS, SEARCH_DELAY_MS, SearchHit, SearchScopeKind,
};
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use crate::search_panel::view_state::{SEARCH_DIM_OPACITY, SearchPanelViewState};
use crate::workbench_app::emit::common::{RenderContext, key as make_key};

/// Default width of the floating `Find in Files` modal (px).
pub(crate) const FIND_DIALOG_DEFAULT_WIDTH_PX: f32 = 760.0;
/// Default height of the floating `Find in Files` modal (px).
pub(crate) const FIND_DIALOG_DEFAULT_HEIGHT_PX: f32 = 600.0;
/// Minimum resizable width of the floating `Find in Files` modal (px).
pub(crate) const FIND_DIALOG_MIN_WIDTH_PX: f32 = 520.0;
/// Minimum resizable height of the floating `Find in Files` modal (px).
pub(crate) const FIND_DIALOG_MIN_HEIGHT_PX: f32 = 360.0;
/// Width of the Replace All summary confirmation card (px).
#[cfg_attr(not(test), allow(dead_code, reason = "Shared geometry constant for Replace All modal"))]
pub(crate) const REPLACE_CONFIRM_CARD_WIDTH_PX: f32 = 440.0;
/// Corner radius matching `RADIUS_PANEL` (px).
pub(crate) const FIND_DIALOG_RADIUS_PX: f32 = 8.0;
/// Top results list split fraction inside the dialog body (`45%`).
pub(crate) const RESULTS_SPLIT_RATIO: f32 = 0.45;
/// Bottom live code preview split fraction inside the dialog body (`55%`).
pub(crate) const PREVIEW_SPLIT_RATIO: f32 = 0.55;
/// Virtual tab suffix identifying an opened Search Editor snapshot.
#[cfg_attr(not(test), allow(dead_code, reason = "Used by build_search_editor_snapshot helper"))]
pub(crate) const SEARCH_EDITOR_TAB_SUFFIX: &str = ".kode-search";

/// Computed layout metrics for the floating `Find in Files` dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FindDialogGeometry {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) results_height: f32,
    pub(crate) preview_height: f32,
    pub(crate) radius: f32,
    pub(crate) search_delay_ms: u64,
    pub(crate) browse_delay_ms: u64,
}

impl FindDialogGeometry {
    /// Clamps requested dimensions into `[520x360, viewport*0.9]` and computes the 45%/55% split.
    #[must_use]
    pub(crate) fn compute(
        requested_w: f32,
        requested_h: f32,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Self {
        let max_w = (viewport_w * 0.9).max(FIND_DIALOG_MIN_WIDTH_PX);
        let max_h = (viewport_h * 0.9).max(FIND_DIALOG_MIN_HEIGHT_PX);
        let width = requested_w.clamp(FIND_DIALOG_MIN_WIDTH_PX, max_w);
        let height = requested_h.clamp(FIND_DIALOG_MIN_HEIGHT_PX, max_h);
        let body_h = (height - 110.0).max(160.0);
        Self {
            width,
            height,
            results_height: body_h * RESULTS_SPLIT_RATIO,
            preview_height: body_h * PREVIEW_SPLIT_RATIO,
            radius: FIND_DIALOG_RADIUS_PX,
            search_delay_ms: SEARCH_DELAY_MS,
            browse_delay_ms: BROWSE_DELAY_MS,
        }
    }

    /// Returns the default `760x600` geometry clamped for the given viewport.
    #[must_use]
    pub(crate) fn default_for_viewport(viewport_w: f32, viewport_h: f32) -> Self {
        Self::compute(
            FIND_DIALOG_DEFAULT_WIDTH_PX,
            FIND_DIALOG_DEFAULT_HEIGHT_PX,
            viewport_w,
            viewport_h,
        )
    }
}

/// Action bundle bound into the floating `Find in Files` modal footer and rows.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FindDialogActions {
    pub(crate) dismiss: Option<BoundAction>,
    pub(crate) open_in_dock: Option<BoundAction>,
    pub(crate) open_in_editor_tab: Option<BoundAction>,
    pub(crate) replace_all: Option<BoundAction>,
}

/// State descriptor driving the floating `Find in Files` dialog emitter.
#[derive(Clone, Debug)]
pub(crate) struct FindInFilesDialogState<'a> {
    pub(crate) open: bool,
    pub(crate) replace_mode: bool,
    pub(crate) query: &'a str,
    pub(crate) selected_index: usize,
    pub(crate) hits: &'a [SearchHit],
    pub(crate) view_state: &'a SearchPanelViewState,
    pub(crate) requested_size: (f32, f32),
}

/// Emits the IDEA-style floating `Find in Files` dialog using strictly in-memory precomputed snippets.
pub(crate) fn emit(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
) {
    if !state.open {
        return;
    }
    let geom = FindDialogGeometry::compute(
        state.requested_size.0,
        state.requested_size.1,
        context.viewport.width.0,
        context.viewport.height.0,
    );
    let node: NodeKey = make_key("kode/overlay/find_in_files");
    writer.container(node, context.styles.shell.dock.body, |w| {
        // Header toolbar: mode label + scope pills + file mask summary.
        let scope_label = match &state.view_state.scope.kind {
            SearchScopeKind::Project => "In Project",
            SearchScopeKind::Directory(dir) => dir.as_str(),
            SearchScopeKind::OpenOnly => "Open Files",
        };
        let title = if state.replace_mode {
            "Replace in Files"
        } else {
            "Find in Files"
        };
        w.container(node.child(1), context.styles.shell.frame.fit_row, |hw| {
            hw.text_static(node.child(2), context.styles.text.title, title);
            hw.text_styled(node.child(3), context.styles.text.muted, scope_label);
            if let Some(mask) = state.view_state.scope.file_mask.as_deref() {
                hw.text_styled(node.child(4), context.styles.text.dim, mask);
            }
        });
        // Query summary bar.
        let query_label = if state.query.is_empty() {
            "Search…"
        } else {
            state.query
        };
        w.text_styled(node.child(5), context.styles.text.body, query_label);
        // Results list (top 45%), dimmed to 0.45 while a newer search generation runs.
        let list_style = if state.view_state.refreshing {
            context.styles.search_panel.dimmed_results
        } else {
            context.styles.shell.dock.body
        };
        w.container(node.child(10), list_style, |lw| {
            let max_rows = ((geom.results_height / 24.0).floor() as usize).max(1);
            for (idx, hit) in state.hits.iter().take(max_rows).enumerate() {
                let row_node = node.child(100 + idx as u64);
                let text = format!(
                    "{}:{}  {}",
                    hit.path,
                    hit.line,
                    if hit.snippet.is_empty() {
                        hit.matched_text.as_str()
                    } else {
                        hit.snippet.as_ref()
                    }
                );
                lw.text_styled(row_node, context.styles.text.muted, &text);
            }
        });
        // Live preview pane (bottom 55%) using precomputed worker snippet — zero disk I/O.
        w.container(node.child(20), context.styles.shell.dock.body, |pw| {
            if let Some(selected) = state.hits.get(state.selected_index) {
                let header = format!("{}:{}", selected.path, selected.line);
                pw.text_styled(node.child(21), context.styles.text.title, &header);
                let body = if selected.snippet.is_empty() {
                    selected.matched_text.as_str()
                } else {
                    selected.snippet.as_ref()
                };
                pw.text_styled(node.child(22), context.styles.text.body, body);
            } else {
                pw.text_static(node.child(21), context.styles.text.dim, "No match selected");
            }
        });
        emit_dialog_footer(w, context, node, state, actions);
    });
}

/// Emits the dialog footer with match count, refreshing indicator, and action buttons.
fn emit_dialog_footer(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    state: &FindInFilesDialogState<'_>,
    actions: FindDialogActions,
) {
    let status = if state.view_state.refreshing {
        format!(
            "{} matches (updating, opacity {:.2})",
            state.hits.len(),
            SEARCH_DIM_OPACITY
        )
    } else {
        format!("{} matches", state.hits.len())
    };
    writer.container(node.child(30), context.styles.shell.frame.fit_row, |fw| {
        fw.text_styled(node.child(31), context.styles.text.dim, &status);
        if let Some(act) = actions.open_in_dock {
            fw.begin_container(node.child(32), context.styles.shell.controls.header_icon_button);
            fw.on_click(act);
            fw.text_static(node.child(33), context.styles.text.body, "Open in Find Window");
            fw.end();
        }
        if let Some(act) = actions.open_in_editor_tab {
            fw.begin_container(node.child(34), context.styles.shell.controls.header_icon_button);
            fw.on_click(act);
            fw.text_static(node.child(35), context.styles.text.body, "Open in Editor Tab");
            fw.end();
        }
        if state.replace_mode
            && let Some(act) = actions.replace_all
        {
            fw.begin_container(node.child(36), context.styles.shell.controls.header_icon_button);
            fw.on_click(act);
            fw.text_static(node.child(37), context.styles.text.accent, "Replace All");
            fw.end();
        }
        if let Some(act) = actions.dismiss {
            fw.begin_container(node.child(38), context.styles.shell.controls.header_icon_button);
            fw.on_click(act);
            fw.text_static(node.child(39), context.styles.text.muted, "Close");
            fw.end();
        }
    });
}

/// Builds a virtual `.kode-search` tab title and formatted text snapshot for `Open in Editor`.
#[cfg_attr(not(test), allow(dead_code, reason = "Helper for opening search results in editor tab"))]
#[must_use]
pub(crate) fn build_search_editor_snapshot(query: &str, hits: &[SearchHit]) -> (String, String) {
    let label = if query.trim().is_empty() {
        format!("results{SEARCH_EDITOR_TAB_SUFFIX}")
    } else {
        let slug: String = query
            .chars()
            .take(24)
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect();
        format!("{slug}{SEARCH_EDITOR_TAB_SUFFIX}")
    };
    let mut out = String::new();
    out.push_str(&format!("# Search: {query} ({} matches)\n\n", hits.len()));
    for hit in hits {
        let snippet = if hit.snippet.is_empty() {
            hit.matched_text.as_str()
        } else {
            hit.snippet.as_ref()
        };
        out.push_str(&format!("{}:{}:{}  {snippet}\n", hit.path, hit.line, hit.column));
    }
    (label, out)
}
