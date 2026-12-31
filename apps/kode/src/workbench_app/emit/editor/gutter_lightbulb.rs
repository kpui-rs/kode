// @author kongweiguang
#![deny(unsafe_code)]

//! Clickable gutter quick-fix lightbulb rendered on the active caret line without shifting layout.
//!
//! Emits strictly out of flex flow (`LocalOffset::apply_box`) so gutter width stays constant
//! across clean lines and fixable lines, preventing any horizontal jitter as the caret moves.

use kpui::kit::LocalOffset;
use kpui::prelude::{
    LayoutOverride, LayoutOverrideFlags, NodeKey, SemanticRole, SlotWriter,
};

use super::row_chrome;
use crate::icons::KodeIcon;
use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::i18n::tr;

/// Stable semantic node key for the single active-line gutter quick-fix lightbulb button.
pub(crate) const GUTTER_LIGHTBULB_KEY: NodeKey = NodeKey::from_str("kode/editor/gutter-lightbulb");

/// Slot width reserved in the empty `fold_slot` column on non-foldable lines.
const BULB_SLOT_W_PX: f32 = 16.0;
/// Compact slot width when a fold chevron occupies `fold_slot` and the bulb replaces the dot.
const BULB_COMPACT_W_PX: f32 = 14.0;
/// Square SVG glyph side length on non-foldable lines.
const BULB_ICON_PX: f32 = 13.0;
/// Square SVG glyph side length when sharing the left margin beside a fold chevron.
const BULB_COMPACT_ICON_PX: f32 = 12.0;

/// Returns `true` when the active caret line has at least one built-in quick fix or open LSP
/// code action, authorizing the gutter lightbulb button for that row only.
#[must_use]
pub(crate) fn should_emit_lightbulb(
    context: &RenderContext<'_>,
    line_number: u64,
    active: bool,
) -> bool {
    if !active {
        return false;
    }
    let has_fanout_fix = context
        .diagnostics_fanout
        .is_some_and(|f| f.quick_fix_lines.contains(&line_number));
    let has_open_action = context.lsp_bridge.is_some_and(|b| {
        let ca = &b.intel().code_actions;
        ca.open && !ca.items.is_empty()
    });
    has_fanout_fix || has_open_action
}

/// Parameters controlling out-of-flow placement of the active-line gutter lightbulb button.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GutterLightbulbArgs {
    pub(crate) line_number: u64,
    pub(crate) fold_slot_empty: bool,
    pub(crate) total_gutter_w: f32,
    pub(crate) line_num_col_w: f32,
    pub(crate) blame_open: bool,
    pub(crate) row_h: f32,
}

/// Emits the clickable amber lightbulb button inside the gutter without changing gutter width.
pub(crate) fn emit_gutter_lightbulb(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    args: GutterLightbulbArgs,
) {
    let min_x = if args.blame_open {
        super::blame_gutter::BLAME_GUTTER_WIDTH_PX + 1.0
    } else {
        1.0
    };
    let (bulb_x, bulb_w, icon_px) = if args.fold_slot_empty {
        // Sit centered in the unused 16px fold slot (`pad_right = 4, git = 7, gap = 6, fold = 16`).
        let fold_x = args.total_gutter_w - 4.0 - 7.0 - 6.0 - BULB_SLOT_W_PX;
        (fold_x.max(min_x), BULB_SLOT_W_PX, BULB_ICON_PX)
    } else {
        let left_x =
            args.total_gutter_w - row_chrome::GUTTER_RIGHT_CHROME_W - args.line_num_col_w - 10.0;
        (left_x.max(min_x), BULB_COMPACT_W_PX, BULB_COMPACT_ICON_PX)
    };
    let label = tr("editor-quick-fix-lightbulb-a11y");
    writer.begin_container(GUTTER_LIGHTBULB_KEY, context.styles.shell.editor.tab_close);
    LocalOffset::apply_box(writer, bulb_x, 0.0, bulb_w, args.row_h);
    writer.a11y(SemanticRole::Button, &label);
    writer.on_click(context.routes.lsp_w9.open_quick_fix_menu.bind(args.line_number));
    writer.icon_source(
        GUTTER_LIGHTBULB_KEY.child(1),
        KodeIcon::Lightbulb.source(),
        context.styles.text.warn,
    );
    if let Ok(icon_ov) = LayoutOverride::new_checked(
        icon_px,
        icon_px,
        0.0,
        0.0,
        LayoutOverrideFlags::FIXED_W | LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(icon_ov);
    }
    writer.end();
}

#[cfg(test)]
#[path = "gutter_lightbulb_tests.rs"]
mod tests;
