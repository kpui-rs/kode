// @author kongweiguang

//! Unit tests verifying razor-straight 50/50 Side-by-Side Diff layout geometry.

use kpui::prelude::{Px, Sizing};

use super::{
    connector_v_layout, divider_v_layout, fold_bar_layout, half_header_layout, half_pane_layout,
    header_row_layout, sbs_center_gutter_layout,
};
use crate::workbench_app::controller::GitLogController;

#[test]
fn side_by_side_half_panes_use_grow_min_zero_and_shared_row_height() {
    let expected_grow = Sizing::Grow {
        weight: 1.0,
        min: Some(Px(0.0)),
        max: None,
    };
    let expected_row_h = Sizing::Fixed(Px(GitLogController::DIFF_ROW_HEIGHT_PX as f32));
    let expected_header_h = Sizing::Fixed(Px(GitLogController::DIFF_HEADER_HEIGHT_PX as f32));

    let half_pane = half_pane_layout();
    assert_eq!(half_pane.width(), expected_grow);
    assert_eq!(half_pane.height(), expected_row_h);

    let half_header = half_header_layout();
    assert_eq!(half_header.width(), expected_grow);
    assert_eq!(half_header.height(), expected_header_h);

    assert_eq!(header_row_layout().height(), expected_header_h);
    assert_eq!(fold_bar_layout().height(), expected_row_h);

    // Toolbar dividers stay 1px while the IDEA Side-by-Side center gutter is 24px.
    assert_eq!(divider_v_layout().width(), Sizing::Fixed(Px(1.0)));
    assert_eq!(connector_v_layout().width(), Sizing::Fixed(Px(1.0)));
    assert_eq!(sbs_center_gutter_layout().width(), Sizing::Fixed(Px(24.0)));
}
