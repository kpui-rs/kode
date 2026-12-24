// @author kongweiguang

//! Native overflow, Settings, and close-negotiation overlay composition.

mod branch;
mod close;
pub(crate) mod context_menu;
mod menu;
mod prompt;
mod settings;

use kpui::prelude::SlotWriter;

use super::common::RenderContext;

/// Emits overlays after the base shell so their interactive nodes paint last.
pub(crate) fn emit(writer: &mut SlotWriter, context: &RenderContext<'_>) {
    menu::emit(writer, context);
    settings::emit(writer, context);
    prompt::emit(writer, context);
    close::emit(writer, context);
}
