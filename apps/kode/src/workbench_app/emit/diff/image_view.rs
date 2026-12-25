// @author kongweiguang
#![deny(unsafe_code)]
#![cfg_attr(not(test), allow(dead_code, reason = "Image Diff viewer primitives wired during Wave E integration"))]

//! Image Diff view state and toolbar (`Fit`, `1:1`, `Split` slider, `OnionSkin` opacity).

use kode_git::{ImageDiffMode, ImageDiffSnapshot};
use kpui::prelude::{BoundAction, NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;

/// Interactive state for the Image Diff viewer (`Fit`, `ActualSize`, `Split`, `OnionSkin`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ImageDiffViewState {
    pub(crate) mode: ImageDiffMode,
}

impl Default for ImageDiffViewState {
    fn default() -> Self {
        Self {
            mode: ImageDiffMode::Fit,
        }
    }
}

impl ImageDiffViewState {
    /// Switches to Fit-to-Window scaling.
    #[allow(dead_code, reason = "Bound to Fit chip in Image Diff toolbar")]
    pub(crate) fn set_fit(&mut self) {
        self.mode = ImageDiffMode::Fit;
    }

    /// Switches to `1:1` actual pixel size.
    #[allow(dead_code, reason = "Bound to 1:1 chip in Image Diff toolbar")]
    pub(crate) fn set_actual_size(&mut self) {
        self.mode = ImageDiffMode::ActualSize;
    }

    /// Switches to vertical split slider mode, clamping ratio to `0.0..=1.0`.
    pub(crate) fn set_split(&mut self, ratio: f32) {
        self.mode = ImageDiffMode::Split(ratio.clamp(0.0, 1.0));
    }

    /// Switches to onion-skin alpha overlay mode, clamping opacity to `0.0..=1.0`.
    pub(crate) fn set_onion_skin(&mut self, opacity: f32) {
        self.mode = ImageDiffMode::OnionSkin(opacity.clamp(0.0, 1.0));
    }
}

/// Optional callbacks binding the Image Diff mode toolbar.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ImageDiffActions {
    pub(crate) fit: Option<BoundAction>,
    pub(crate) actual_size: Option<BoundAction>,
    pub(crate) split: Option<BoundAction>,
    pub(crate) onion_skin: Option<BoundAction>,
}

/// Emits the Image Diff header bar showing mode switches and pixel/byte delta badge.
#[allow(dead_code, reason = "Ready Image Diff surface wired when an image file is diffed")]
pub(crate) fn emit_image_diff_view(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    snapshot: &ImageDiffSnapshot,
    state: ImageDiffViewState,
    actions: ImageDiffActions,
) {
    let styles = &context.styles.shell.git_diff;
    let delta_label = snapshot.format_delta_badge();
    writer.container(node, styles.diff_scroll, |writer| {
        let bar = node.child(1);
        writer.container(bar, styles.diff_toolbar, |writer| {
            emit_mode_chip(
                writer,
                context,
                bar.child(1),
                "Fit",
                matches!(state.mode, ImageDiffMode::Fit),
                actions.fit,
            );
            emit_mode_chip(
                writer,
                context,
                bar.child(2),
                "1:1",
                matches!(state.mode, ImageDiffMode::ActualSize),
                actions.actual_size,
            );
            emit_mode_chip(
                writer,
                context,
                bar.child(3),
                "Split",
                matches!(state.mode, ImageDiffMode::Split(_)),
                actions.split,
            );
            emit_mode_chip(
                writer,
                context,
                bar.child(4),
                "Onion Skin",
                matches!(state.mode, ImageDiffMode::OnionSkin(_)),
                actions.onion_skin,
            );
            writer.text_styled(bar.child(5), context.styles.text.muted, &delta_label);
        });
    });
}

fn emit_mode_chip(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    label: &str,
    active: bool,
    action: Option<BoundAction>,
) {
    let styles = &context.styles.shell.git_diff;
    let style = if active {
        styles.log_chip_active
    } else {
        styles.log_chip
    };
    writer.begin_container(node, style);
    if let Some(bound) = action {
        writer.on_click(bound);
    }
    writer.text_styled(node.child(1), context.styles.text.inherit_sm, label);
    writer.end();
}
