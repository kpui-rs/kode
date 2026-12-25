// @author kongweiguang
#![deny(unsafe_code)]

//! Density minimap band styles and emission for the editor right-hand rail.

use kpui::kernel::RegisterError;
use kpui::prelude::{
    AppSetup, ColorVal, CursorIcon, Edges, NodeKey, PaintOverride, PaintStyle, Px, Route, Sizing,
    SlotWriter, StyleEntry, StyleId, TransitionSpec, ValueState, VariantSet,
};
use kpui::style::AlignItems;
use kpui::types::{Color, Corners, StateMask};

use kode_editor::minimap::{MINIMAP_WIDTH_PX, MinimapSnapshot};

use super::MinimapBand;
use crate::workbench_app::chrome::{column, grow};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::theme::ThemeColors;

/// Pre-registered Wave 8.5 style bundle for clickable density minimap bands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MinimapBandStyles {
    pub(crate) rail: StyleId,
    pub(crate) bands: [StyleId; 5],
    pub(crate) changed: StyleId,
}

impl MinimapBandStyles {
    /// Registers clickable density tiers using `CursorIcon::Pointer` and `TransitionSpec::micro()`.
    pub(crate) fn register(
        setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
        colors: ThemeColors,
    ) -> Result<Self, RegisterError> {
        let sp = kpui::style::tokens::SpacingScale::default();
        let rail = setup
            .intern_style(
                StyleEntry::new()
                    .with_layout(
                        column(
                            Sizing::Fixed(Px(MINIMAP_WIDTH_PX)),
                            grow(),
                            Edges::new(sp.s4(), sp.s4(), sp.s4(), sp.s4()),
                            AlignItems::Stretch,
                        )
                        .with_gap(Px(1.0)),
                    )
                    .with_paint(PaintStyle::new().with_background(ColorVal::literal(colors.dock)))
                    .with_cursor(CursorIcon::Pointer),
            )
            .map_err(|_| RegisterError::RegistryFull)?;
        let alphas = [0_u8, 42, 82, 130, 185];
        let mut bands = [rail; 5];
        let hover_bg = kpui::kit::with_alpha(colors.accent, 96.0 / 255.0);
        for (idx, alpha) in alphas.into_iter().enumerate() {
            let bg = if alpha == 0 {
                Color::TRANSPARENT
            } else {
                kpui::kit::with_alpha(colors.text_muted, f32::from(alpha) / 255.0)
            };
            bands[idx] = intern_band(setup, bg, hover_bg)?;
        }
        let changed = intern_band(setup, colors.git_m, colors.accent)?;
        Ok(Self {
            rail,
            bands,
            changed,
        })
    }
}

/// Converts a document-wide `MinimapSnapshot` into renderer bands covering the full file.
#[must_use]
pub(crate) fn snapshot_to_bands(snapshot: &MinimapSnapshot) -> Vec<MinimapBand> {
    snapshot
        .blocks()
        .iter()
        .map(|block| {
            let density_0_to_4 = ((u16::from(block.density()) * 4) / 255).min(4) as u8;
            MinimapBand {
                start_line: block.first_line().saturating_add(1) as usize,
                end_line: block.end_line() as usize,
                density_0_to_4,
                has_change: false,
            }
        })
        .collect()
}

/// Emits clickable density minimap bands jumping to each band's `start_line`.
pub(crate) fn emit_minimap_bands(
    writer: &mut SlotWriter,
    node: NodeKey,
    styles: &MinimapBandStyles,
    bands: &[MinimapBand],
    jump_route: Route<u64>,
) {
    writer.begin_container(node, styles.rail);
    for (idx, band) in bands.iter().enumerate() {
        let level = (band.density_0_to_4 as usize).min(4);
        let style = if band.has_change {
            styles.changed
        } else {
            styles.bands[level]
        };
        let row_node = node.child(1 + idx as u64);
        writer.begin_container(row_node, style);
        writer.on_click(jump_route.bind(band.start_line as u64));
        writer.end();
    }
    writer.end();
}

const MINIMAP_BAR_HEIGHT: Px = Px(3.0); // TOKEN-ALLOW: 3px density minimap bar height

/// Registers one clickable 3px minimap bar with subtle hover highlight.
fn intern_band(
    setup: &mut AppSetup<'_, ValueState<WorkbenchState>, WorkbenchMsg>,
    bg: Color,
    hover_bg: Color,
) -> Result<StyleId, RegisterError> {
    let variants = VariantSet::new().with_rule(
        StateMask::HOVER,
        PaintOverride::new().with_background(ColorVal::literal(hover_bg)),
    );
    setup
        .intern_style(
            StyleEntry::new()
                .with_layout(column(
                    grow(),
                    Sizing::Fixed(MINIMAP_BAR_HEIGHT),
                    Edges::all(Px(0.0)),
                    AlignItems::Stretch,
                ))
                .with_paint(
                    PaintStyle::new()
                        .with_background(ColorVal::literal(bg))
                        .with_corner_radii(Corners::all(Px(1.0))),
                )
                .with_variants(variants)
                .with_cursor(CursorIcon::Pointer)
                .with_transition(TransitionSpec::micro()),
        )
        .map_err(|_| RegisterError::RegistryFull)
}
