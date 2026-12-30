// @author kongweiguang
#![deny(unsafe_code)]

//! Pointer-link hit testing and immediate invalidation of transient hover UI.

use std::time::Instant;

use kode_lsp::HoverDwellKey;
use kpui::platform::{PlatformCommand, PlatformEvent, PointerButton};
use kpui::prelude::{CursorIcon, EventCtx, Point, Px, Size};

use crate::workbench_app::input::diff_lsp_events::async_navigation::{
    begin_navigation, clear_hover,
};
use crate::workbench_app::lsp::real_ops::async_navigation::NavigationKind;
use crate::workbench_app::lsp_bridge::PointerHover;
use crate::workbench_app::messages::WorkbenchState;

#[path = "hover_local.rs"]
mod hover_local;

use super::pointer::{EditorPointerTarget, resolve_doc_byte, resolve_pointer_target_with_state};

/// Handles hover lifetime before other input routes, consuming only a successful Ctrl+Click hit.
pub(crate) fn handle_event(
    state: &mut WorkbenchState,
    ctrl_held: bool,
    event: &PlatformEvent,
    ctx: &EventCtx<'_>,
) -> (bool, bool) {
    if let PlatformEvent::PointerMoved { position, .. } = event {
        state.shell.w6.last_pointer_pos = Some(*position);
        if pointer_over_hover_card(state, *position) {
            return (false, false);
        }
    }
    if let PlatformEvent::PointerWheel { delta, .. } = event
        && let Some(point) = state.shell.w6.last_pointer_pos
        && pointer_over_hover_card(state, point)
    {
        let changed = state.lsp_bridge.scroll_hover_blocks(delta.y.0);
        return (changed, true);
    }
    if let Some(changed) = teardown_for_event(state, ctrl_held, event) {
        return (changed, false);
    }
    match event {
        PlatformEvent::KeyInput {
            virtual_key: 0x11 | 0xA2 | 0xA3,
            pressed: true,
            ..
        } => {
            let changed = state
                .shell
                .w6
                .last_pointer_pos
                .is_some_and(|point| update(state, ctx, point));
            (changed, false)
        }
        PlatformEvent::PointerMoved { position, .. } => {
            if ctrl_held {
                (update(state, ctx, *position), false)
            } else if let Some(diag_hits) = hit_diagnostic_at_pointer(state, ctx, *position) {
                let card = build_diagnostic_hover_card(&diag_hits);
                let prev_blocks = state.lsp_bridge.active_hover().map(|h| h.card.blocks.clone());
                state.lsp_bridge.show_diagnostic_hover_card(
                    card,
                    position.x.0 as i32,
                    position.y.0 as i32,
                );
                if let Some(hover) = hit_symbol(state, ctx, *position) {
                    schedule_plain_hover(state, hover);
                }
                let changed = prev_blocks.as_deref()
                    != state.lsp_bridge.active_hover().map(|h| h.card.blocks.as_slice());
                (changed, false)
            } else if let Some(hover) = hit_symbol(state, ctx, *position) {
                let previous = state
                    .lsp_bridge
                    .dwell_hover()
                    .map(|target| (target.start, target.end));
                schedule_plain_hover(state, hover);
                let changed = previous
                    != state
                        .lsp_bridge
                        .dwell_hover()
                        .map(|target| (target.start, target.end));
                (changed, false)
            } else {
                (teardown_if_active(state), false)
            }
        }
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: true,
            position,
            ..
        } if ctrl_held => {
            if let Some(hover) = hit_symbol(state, ctx, *position) {
                let anchor = Some((position.x.0 as i32, position.y.0 as i32));
                let _ =
                    begin_navigation(state, NavigationKind::Definition, Some(hover.start), anchor);
                (true, true)
            } else {
                (teardown_if_active(state), false)
            }
        }
        _ => (false, false),
    }
}

/// Clears the link on the same event that invalidates its geometry or document.
fn teardown_for_event(
    state: &mut WorkbenchState,
    ctrl_held: bool,
    event: &PlatformEvent,
) -> Option<bool> {
    match event {
        PlatformEvent::KeyInput {
            virtual_key: 0x11 | 0xA2 | 0xA3,
            pressed: false,
            ..
        } => Some(teardown(state)),
        PlatformEvent::PointerLeft { .. }
        | PlatformEvent::Focused { focused: false, .. }
        | PlatformEvent::PointerWheel { .. }
        | PlatformEvent::TextInput { .. }
        | PlatformEvent::ImeComposition { .. }
        | PlatformEvent::ImeCompositionUpdate { .. } => Some(teardown_if_active(state)),
        PlatformEvent::PointerButton {
            button: PointerButton::Primary,
            pressed: true,
            ..
        } if !ctrl_held => Some(teardown_if_active(state)),
        PlatformEvent::KeyInput {
            virtual_key:
                0x08 | 0x0D | 0x09 | 0x1B | 0x21 | 0x22 | 0x23 | 0x24 | 0x25 | 0x26 | 0x27 | 0x28
                | 0x2E,
            pressed: true,
            ..
        } => Some(teardown_if_active(state)),
        PlatformEvent::KeyInput {
            virtual_key: 0x56 | 0x58 | 0x59 | 0x5A,
            pressed: true,
            modifiers,
            ..
        } if modifiers & 2 != 0 => Some(teardown_if_active(state)),
        PlatformEvent::KeyInput {
            virtual_key,
            pressed: true,
            ..
        } if !matches!(*virtual_key, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
            && state.lsp_bridge.active_hover().is_some() =>
        {
            Some(teardown_if_active(state))
        }
        _ => None,
    }
}

/// Resolves one symbol and dispatches only when the hovered span actually changes.
fn update(state: &mut WorkbenchState, ctx: &EventCtx<'_>, point: Point<Px>) -> bool {
    let Some(hover) = hit_symbol(state, ctx, point) else {
        return teardown_if_active(state);
    };
    if hover_local::lsp_supports_definition(state) {
        install_hover(state, hover)
    } else {
        hover_local::apply_local_ctrl_hover(state, hover, set_cursor, teardown_if_active)
    }
}

/// Installs the pointer cursor and schedules a dwell request for a new symbol span.
fn install_hover(state: &mut WorkbenchState, hover: PointerHover) -> bool {
    let key = hover_dwell_key(state, &hover);
    let scheduled = state
        .lsp_bridge
        .schedule_hover_target(hover, key, Instant::now(), true);
    set_cursor(state, CursorIcon::Pointer);
    if scheduled {
        super::super::diff_lsp_events::async_navigation::schedule_wake(state, 305);
    }
    true
}

/// Schedules a plain pointer dwell request without adding a navigation link underline.
fn schedule_plain_hover(state: &mut WorkbenchState, hover: PointerHover) {
    let key = hover_dwell_key(state, &hover);
    let scheduled = state
        .lsp_bridge
        .schedule_hover_target(hover, key, Instant::now(), false);
    if scheduled {
        super::super::diff_lsp_events::async_navigation::schedule_wake(state, 305);
    }
}

/// Builds a document-and-stamp keyed dwell probe for the current symbol span.
fn hover_dwell_key(state: &WorkbenchState, hover: &PointerHover) -> HoverDwellKey {
    let (view_id, doc_rev) = state
        .controller
        .try_borrow()
        .ok()
        .and_then(|controller| {
            let view = controller.active_view_id()?.raw();
            let (_, rev) = controller.active_document_identity()?;
            Some((view, rev))
        })
        .unwrap_or((0, 0));
    HoverDwellKey {
        view_id,
        doc_rev,
        byte_offset: hover.start as usize,
    }
}

/// Tests whether a pointer position falls inside the visible edge-clamped hover card.
fn pointer_over_hover_card(state: &WorkbenchState, point: Point<Px>) -> bool {
    if !state.lsp_bridge.has_hover_visual() {
        return false;
    }
    let Some(hover) = state.lsp_bridge.active_hover() else {
        return false;
    };
    let viewport = Size::new(
        Px(state.shell.viewport_width),
        Px(state.shell.viewport_height),
    );
    let rect = crate::workbench_app::emit::overlays::lsp_popups::hover_card_rect(
        Point::new(Px(hover.anchor_x as f32), Px(hover.anchor_y as f32)),
        viewport,
        state.shell.scale_factor,
    );
    point.x.0 >= rect.origin.x.0
        && point.x.0 < rect.origin.x.0 + rect.size.width.0
        && point.y.0 >= rect.origin.y.0
        && point.y.0 < rect.origin.y.0 + rect.size.height.0
}

/// Cheaply rejects points outside `kode/editor/surface` before borrowing the controller.
fn pointer_inside_editor_surface(ctx: &EventCtx<'_>, point: Point<Px>) -> bool {
    let Some(hit) = ctx.hit_test(point) else {
        return false;
    };
    let surface_key = kpui::prelude::LocalNodeKey::semantic(super::pointer::EDITOR_SURFACE_KEY);
    hit.local_key() == surface_key
        || ctx
            .ancestors(hit)
            .any(|ancestor| ancestor.local_key() == surface_key)
}

/// Resolves the `(line_number, doc_byte)` under `point` inside `kode/editor/surface`.
fn resolve_editor_line_byte(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    point: Point<Px>,
) -> Option<(u64, u64)> {
    if !super::super::filter::editor_owns_input(state)
        || !pointer_inside_editor_surface(ctx, point)
    {
        return None;
    }
    let visible = {
        let controller = state.controller.try_borrow().ok()?;
        let total = controller.active_line_count();
        let start = controller.active_view_state().scroll_line.min(total.saturating_sub(1));
        (start..total.min(start.saturating_add(controller.visible_lines_count().max(1))))
            .map(|line| line + 1)
            .collect::<Vec<_>>()
    };
    let target = resolve_pointer_target_with_state(state, ctx, point, &visible);
    let EditorPointerTarget::CodeLine { line_number, .. } = target else {
        return None;
    };
    let offset = resolve_doc_byte(state, target)?;
    Some((line_number, offset))
}

/// Resolves active-document diagnostics whose squiggle range covers the pointer position.
fn hit_diagnostic_at_pointer(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    point: Point<Px>,
) -> Option<Vec<crate::workbench_app::lsp::sync::hover_query::DiagnosticHoverInfo>> {
    let (line_number, offset) = resolve_editor_line_byte(state, ctx, point)?;
    let controller = state.controller.try_borrow().ok()?;
    let (line_start, _) = controller.line_byte_range_for_view(line_number)?;
    let local_col = offset.checked_sub(line_start)?;
    let hits = controller.diagnostics_at_position(line_number, local_col);
    (!hits.is_empty()).then_some(hits)
}

/// Builds a structured `HoverCardModel` placing diagnostic banners prominently at the top.
pub(crate) fn build_diagnostic_hover_card(
    hits: &[crate::workbench_app::lsp::sync::hover_query::DiagnosticHoverInfo],
) -> kode_lsp::HoverCardModel {
    use crate::workbench_app::emit::bottom::problems::collapse_diagnostic_message;
    use crate::workbench_app::lsp::sync::DiagnosticSeverityKind;
    let blocks = hits
        .iter()
        .map(|d| kode_lsp::HoverBlock::DiagnosticBanner {
            is_error: d.severity == DiagnosticSeverityKind::Error,
            code: d.source_code_badge(),
            message: collapse_diagnostic_message(&d.message),
        })
        .collect();
    kode_lsp::HoverCardModel { blocks, range: None }
}

/// Converts shaped editor hit geometry into a UTF-8 identifier span.
fn hit_symbol(
    state: &WorkbenchState,
    ctx: &EventCtx<'_>,
    point: Point<Px>,
) -> Option<PointerHover> {
    let (line_number, offset) = resolve_editor_line_byte(state, ctx, point)?;
    let controller = state.controller.try_borrow().ok()?;
    let (line_start, _) = controller.line_byte_range_for_view(line_number)?;
    let text = controller.line_text_for_view(line_number)?;
    let local = usize::try_from(offset.checked_sub(line_start)?).ok()?;
    // Leave URLs and `path:line[:col]` tokens to the clickable link handler on Ctrl+Click.
    if crate::workbench_app::navigation::links::link_at_byte(&text, local).is_some() {
        return None;
    }
    let (start, end) = identifier_span(&text, local)?;
    Some(PointerHover {
        start: line_start + start as u64,
        end: line_start + end as u64,
        anchor_x: point.x.0 as i32,
        anchor_y: point.y.0 as i32,
    })
}

/// Finds Unicode identifier boundaries without slicing through UTF-8 code points.
fn identifier_span(text: &str, local: usize) -> Option<(usize, usize)> {
    if local >= text.len() || !text.is_char_boundary(local) {
        return None;
    }
    let is_ident = |ch: char| ch.is_alphanumeric() || ch == '_';
    if !text[local..].chars().next().is_some_and(is_ident) {
        return None;
    }
    let start = text[..local]
        .char_indices()
        .rev()
        .find(|(_, ch)| !is_ident(*ch))
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let end = text[local..]
        .char_indices()
        .find(|(_, ch)| !is_ident(*ch))
        .map_or(text.len(), |(index, _)| local + index);
    (start < end).then_some((start, end))
}

/// Avoids changing the cursor when no pointer link or hover card exists.
pub(super) fn teardown_if_active(state: &mut WorkbenchState) -> bool {
    if state.lsp_bridge.has_hover_visual() {
        teardown(state)
    } else {
        false
    }
}

/// Clears the visual link and sends cancellation without waiting for the server.
fn teardown(state: &mut WorkbenchState) -> bool {
    clear_hover(state)
}

/// Uses the existing platform command path so cursor feedback is immediate.
pub(super) fn set_cursor(state: &mut WorkbenchState, cursor: CursorIcon) {
    state.pending_commands.push(PlatformCommand::SetCursor {
        window: state.window_id,
        cursor,
    });
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use kpui::platform::{PlatformCommand, PlatformEvent};
    use kpui::prelude::{CursorIcon, Point, Px, WindowId};

    use super::{identifier_span, install_hover, teardown_for_event};
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::lsp_bridge::PointerHover;
    use crate::workbench_app::messages::WorkbenchState;

    /// Builds a headless state; no native window or language server is started.
    fn state() -> WorkbenchState {
        let controller = KodeWorkbench::new(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or_else(|e| panic!("workbench: {e}"));
        WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID)
    }

    /// Release, blur, scroll, edit, and pointer leave clear link and tooltip in the same event.
    #[test]
    fn pointer_link_tears_down_immediately_for_all_lifetime_events() {
        let mut state = state();
        let events = [
            PlatformEvent::KeyInput {
                window: WindowId::INVALID,
                virtual_key: 0x11,
                pressed: false,
                modifiers: 0,
            },
            PlatformEvent::Focused {
                window: WindowId::INVALID,
                focused: false,
            },
            PlatformEvent::PointerWheel {
                window: WindowId::INVALID,
                delta: Point::new(Px(0.0), Px(20.0)),
            },
            PlatformEvent::TextInput {
                window: WindowId::INVALID,
                text: "x".to_owned(),
                from_ime: false,
            },
            PlatformEvent::PointerLeft {
                window: WindowId::INVALID,
            },
        ];
        for event in events {
            assert!(install_hover(
                &mut state,
                PointerHover {
                    start: 3,
                    end: 9,
                    anchor_x: 40,
                    anchor_y: 20
                }
            ));
            assert!(matches!(
                state.pending_commands.last(),
                Some(PlatformCommand::SetCursor {
                    cursor: CursorIcon::Pointer,
                    ..
                })
            ));
            let generation = state.lsp_bridge.pointer_hover_gen();
            assert!(
                state
                    .lsp_bridge
                    .apply_pointer_hover(generation, "fn target()")
            );
            assert_eq!(teardown_for_event(&mut state, true, &event), Some(true));
            assert!(state.lsp_bridge.pointer_hover().is_none());
            assert!(state.lsp_bridge.active_hover().is_none());
            assert!(state.lsp_bridge.pointer_hover_gen() > generation);
            assert!(matches!(
                state.pending_commands.last(),
                Some(PlatformCommand::SetCursor {
                    cursor: CursorIcon::Text,
                    ..
                })
            ));
        }
    }

    /// Document edits and view switches invalidate the same pointer generation.
    #[test]
    fn document_and_view_changes_clear_pointer_hover() {
        let mut state = state();
        state.lsp_bridge.on_document_changed("a.rs", 1, 1);
        for (path, version, view) in [("a.rs", 2, 1), ("a.rs", 2, 2), ("b.rs", 2, 2)] {
            assert!(install_hover(
                &mut state,
                PointerHover {
                    start: 0,
                    end: 1,
                    anchor_x: 1,
                    anchor_y: 1
                }
            ));
            let generation = state.lsp_bridge.pointer_hover_gen();
            assert!(
                state
                    .lsp_bridge
                    .apply_pointer_hover(generation, "signature")
            );
            state.lsp_bridge.on_document_changed(path, version, view);
            assert!(state.lsp_bridge.pointer_hover().is_none());
            assert!(state.lsp_bridge.active_hover().is_none());
            assert!(state.lsp_bridge.pointer_hover_gen() > generation);
        }
    }

    /// Identifier hit testing preserves UTF-8 boundaries and excludes whitespace.
    #[test]
    fn identifier_span_handles_unicode_and_non_symbols() {
        assert_eq!(identifier_span("x 名称_1()", 2), Some((2, 10)));
        assert_eq!(identifier_span("x 名称_1()", 1), None);
        assert_eq!(identifier_span("x 名称_1()", 3), None);
    }
}
