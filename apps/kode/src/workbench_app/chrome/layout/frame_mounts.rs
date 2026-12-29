// @author kongweiguang
#![deny(unsafe_code)]

//! Layout-only mount container styles for the seven independent child scopes inside `REGION_ROOT`.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, DisplayMode, Edges, LayoutStyle, PaintStyle, Px, Sizing, StyleEntry,
    StyleId, ValueState,
};
use kpui::style::{AlignItems, Overflow, OverflowAxes};
use kpui::types::Color;

use super::super::{column, fixed, grow_min_zero, intern, no_padding};
use crate::workbench_app::geometry::{LEFT_DOCK, RIGHT_DOCK, TERMINAL_DEFAULT};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};

/// Transparent host container styles wrapping each mounted child region scope in `REGION_ROOT`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MountStyles {
    pub(crate) topbar: StyleId,
    pub(crate) left: StyleId,
    pub(crate) editor: StyleId,
    pub(crate) right: StyleId,
    pub(crate) bottom_split: StyleId,
    pub(crate) bottom_full: StyleId,
    pub(crate) status: StyleId,
    pub(crate) overlay: StyleId,
    pub(crate) hidden: StyleId,
}

/// Registers every transparent mount container used by `emit::emit_root_shell`.
pub(super) fn register(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
) -> Result<MountStyles, RegisterError> {
    let col = |w, h| column(w, h, no_padding(), AlignItems::Stretch);
    let topbar = mount_style(setup, col(grow_min_zero(), Sizing::FitContent))?;
    // Fixed base dimensions ensure forest child synthetic roots inherit `Grow` rather than
    // `FitContent` so splitter `LayoutOverride` values stretch the mounted dock to full extent.
    let left = mount_style(setup, col(fixed(LEFT_DOCK), grow_min_zero()))?;
    let editor = mount_style(setup, col(grow_min_zero(), grow_min_zero()))?;
    let right = mount_style(setup, col(fixed(RIGHT_DOCK), grow_min_zero()))?;
    let bottom_split = mount_style(setup, col(grow_min_zero(), fixed(TERMINAL_DEFAULT)))?;
    let bottom_full = mount_style(setup, col(grow_min_zero(), grow_min_zero()))?;
    let status = mount_style(setup, col(grow_min_zero(), Sizing::FitContent))?;
    let overlay = mount_style(
        setup,
        LayoutStyle::new()
            .with_display(DisplayMode::Stack)
            .with_width(grow_min_zero())
            .with_height(grow_min_zero())
            .with_padding(no_padding())
            .with_overflow(OverflowAxes::all(Overflow::Clip)),
    )?;
    let hidden = mount_style(
        setup,
        col(fixed(0.0), fixed(0.0)).with_overflow(OverflowAxes::all(Overflow::Clip)),
    )?;
    Ok(MountStyles {
        topbar,
        left,
        editor,
        right,
        bottom_split,
        bottom_full,
        status,
        overlay,
        hidden,
    })
}

/// Registers a transparent, borderless, zero-padding mount slot style.
fn mount_style(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    layout: LayoutStyle,
) -> Result<StyleId, RegisterError> {
    intern(
        setup,
        StyleEntry::new().with_layout(layout).with_paint(
            PaintStyle::new()
                .with_background(ColorVal::literal(Color::TRANSPARENT))
                .with_border_widths(Edges::all(Px(0.0))),
        ),
    )
}
