// @author kongweiguang

//! Piecewise linear anchor-synced scroll mapping and visible-clipped connector bands.

use super::{DiffEngineError, DiffViewRow};
use crate::diff::DiffRow;

/// Paired logical vertical line coordinates shared between left and right panes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiffAnchorPoint {
    /// Left-pane logical coordinate (0-based continuous line units).
    pub left: f64,
    /// Right-pane logical coordinate (0-based continuous line units).
    pub right: f64,
}

/// Strictly monotone piecewise linear map between left and right diff pane scroll offsets.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffScrollMap {
    anchors: Vec<DiffAnchorPoint>,
}

impl DiffScrollMap {
    /// Builds a validated monotone map starting at `(0.0, 0.0)`.
    #[must_use]
    pub fn from_anchors(mut anchors: Vec<DiffAnchorPoint>) -> Self {
        if anchors.is_empty() || anchors[0].left > 0.0 || anchors[0].right > 0.0 {
            anchors.insert(
                0,
                DiffAnchorPoint {
                    left: 0.0,
                    right: 0.0,
                },
            );
        }
        anchors.retain(|anchor| anchor.left.is_finite() && anchor.right.is_finite());
        let mut clean: Vec<DiffAnchorPoint> = Vec::with_capacity(anchors.len());
        for anchor in anchors {
            if let Some(last) = clean.last() {
                if anchor.left <= last.left && anchor.right <= last.right {
                    continue;
                }
                clean.push(DiffAnchorPoint {
                    left: anchor.left.max(last.left),
                    right: anchor.right.max(last.right),
                });
            } else {
                clean.push(anchor);
            }
        }
        Self { anchors: clean }
    }

    /// Returns the anchor points used for piecewise linear interpolation.
    #[must_use]
    pub fn anchors(&self) -> &[DiffAnchorPoint] {
        &self.anchors
    }

    /// Maps a left-pane vertical scroll coordinate onto the matching right-pane coordinate.
    #[must_use]
    pub fn map_left_to_right(&self, left: f64) -> f64 {
        interpolate(&self.anchors, left, true)
    }

    /// Maps a right-pane vertical scroll coordinate onto the matching left-pane coordinate.
    #[must_use]
    pub fn map_right_to_left(&self, right: f64) -> f64 {
        interpolate(&self.anchors, right, false)
    }
}

/// Visual classification for a clipped connector band between the two diff panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectorKind {
    Added,
    Removed,
    Modified,
    /// Relocated code block paired across removed and added hunks.
    Moved,
}

/// Visible-clipped vertical connector band linking corresponding left and right changed spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiffConnectorBand {
    /// Visual change class determining fill color.
    pub kind: ConnectorKind,
    /// Clipped top y coordinate on the left edge (viewport-relative logical pixels).
    pub left_top: f64,
    /// Clipped bottom y coordinate on the left edge (viewport-relative logical pixels).
    pub left_bottom: f64,
    /// Clipped top y coordinate on the right edge (viewport-relative logical pixels).
    pub right_top: f64,
    /// Clipped bottom y coordinate on the right edge (viewport-relative logical pixels).
    pub right_bottom: f64,
}

/// Builds a piecewise linear anchor table from aligned rows.
pub(super) fn build_scroll_map(rows: &[DiffViewRow]) -> DiffScrollMap {
    let mut anchors = vec![DiffAnchorPoint {
        left: 0.0,
        right: 0.0,
    }];
    let mut left_pos = 0.0_f64;
    let mut right_pos = 0.0_f64;
    for row in rows {
        let DiffViewRow::Content { row: content, .. } = row else {
            continue;
        };
        match content {
            DiffRow::Equal(_) => {
                left_pos += 1.0;
                right_pos += 1.0;
                anchors.push(DiffAnchorPoint {
                    left: left_pos,
                    right: right_pos,
                });
            }
            DiffRow::Added(_) => {
                right_pos += 1.0;
            }
            DiffRow::Removed(_) => {
                left_pos += 1.0;
            }
            DiffRow::Modified { .. } => {
                left_pos += 1.0;
                right_pos += 1.0;
                anchors.push(DiffAnchorPoint {
                    left: left_pos,
                    right: right_pos,
                });
            }
            DiffRow::Gap => {}
        }
    }
    if left_pos > 0.0 || right_pos > 0.0 {
        anchors.push(DiffAnchorPoint {
            left: left_pos,
            right: right_pos,
        });
    }
    DiffScrollMap::from_anchors(anchors)
}

/// Computes only the connector polygons overlapping `[viewport_top, viewport_bottom]`.
pub fn compute_visible_connectors(
    visible_rows: &[DiffViewRow],
    row_height: f64,
    viewport_top: f64,
    viewport_bottom: f64,
) -> Result<Vec<DiffConnectorBand>, DiffEngineError> {
    if !row_height.is_finite()
        || row_height <= 0.0
        || !viewport_top.is_finite()
        || !viewport_bottom.is_finite()
        || viewport_bottom < viewport_top
    {
        return Err(DiffEngineError::InvalidViewport);
    }
    let moved = super::moved::detect_moved_blocks(visible_rows);
    let mut bands = Vec::new();
    let mut index = 0_usize;
    while index < visible_rows.len() {
        let Some(kind) = row_connector_kind(&visible_rows[index], moved.is_row_moved(index)) else {
            index += 1;
            continue;
        };
        let start = index;
        while index < visible_rows.len()
            && row_connector_kind(&visible_rows[index], moved.is_row_moved(index)) == Some(kind)
        {
            index += 1;
        }
        let raw_top = start as f64 * row_height;
        let raw_bottom = index as f64 * row_height;
        if raw_bottom <= viewport_top || raw_top >= viewport_bottom {
            continue;
        }
        let clipped_top = raw_top.max(viewport_top) - viewport_top;
        let clipped_bottom = raw_bottom.min(viewport_bottom) - viewport_top;
        bands.push(DiffConnectorBand {
            kind,
            left_top: clipped_top,
            left_bottom: clipped_bottom,
            right_top: clipped_top,
            right_bottom: clipped_bottom,
        });
    }
    Ok(bands)
}

fn row_connector_kind(row: &DiffViewRow, is_moved: bool) -> Option<ConnectorKind> {
    let DiffViewRow::Content {
        row: content,
        whitespace_ignored: false,
        ..
    } = row
    else {
        return None;
    };
    if is_moved {
        return Some(ConnectorKind::Moved);
    }
    match content {
        DiffRow::Added(_) => Some(ConnectorKind::Added),
        DiffRow::Removed(_) => Some(ConnectorKind::Removed),
        DiffRow::Modified { .. } => Some(ConnectorKind::Modified),
        DiffRow::Equal(_) | DiffRow::Gap => None,
    }
}

fn interpolate(anchors: &[DiffAnchorPoint], value: f64, left_to_right: bool) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    let Some(first) = anchors.first() else {
        return value;
    };
    if anchors.len() == 1 {
        return value;
    }
    let coord = |point: DiffAnchorPoint| -> (f64, f64) {
        if left_to_right {
            (point.left, point.right)
        } else {
            (point.right, point.left)
        }
    };
    let (mut prev_in, mut prev_out) = coord(*first);
    if value <= prev_in {
        return prev_out;
    }
    for point in &anchors[1..] {
        let (next_in, next_out) = coord(*point);
        if value <= next_in {
            let span = next_in - prev_in;
            if span <= f64::EPSILON {
                return next_out;
            }
            let ratio = (value - prev_in) / span;
            return prev_out + ratio * (next_out - prev_out);
        }
        prev_in = next_in;
        prev_out = next_out;
    }
    prev_out + (value - prev_in)
}
