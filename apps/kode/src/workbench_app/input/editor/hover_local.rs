// @author kongweiguang
#![deny(unsafe_code)]

//! Cached zero-LSP `Ctrl+Hover` local Go-to-Definition probe for the active editor.
//!
//! Only invoked when `Ctrl` is actively held and external LSP definition support is
//! unavailable, ensuring plain pointer hover pays zero lookup or cache overhead.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use kpui::prelude::CursorIcon;

use crate::workbench_app::lsp_bridge::PointerHover;
use crate::workbench_app::messages::WorkbenchState;

const MAX_CACHE_ENTRIES: usize = 256;
const RETRY_INTERVAL: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    view_id: u64,
    doc_rev: u64,
    start: u64,
    end: u64,
}

#[derive(Default)]
struct LocalHoverCache {
    scope: (u64, u64),
    entries: HashMap<CacheKey, bool>,
    last_miss_probe: Option<Instant>,
}

thread_local! {
    static LOCAL_HOVER_CACHE: RefCell<LocalHoverCache> = RefCell::new(LocalHoverCache::default());
    #[cfg(test)]
    static LOCAL_PROBE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Checks whether the controller has an active external LSP server supporting definitions.
pub(super) fn lsp_supports_definition(state: &WorkbenchState) -> bool {
    state
        .controller
        .try_borrow()
        .is_ok_and(|controller| controller.lsp_supports_definition())
}

/// Applies a zero-LSP `Ctrl+Hover` link when `local_def` resolves the hovered identifier.
///
/// Reuses a bounded per-`(view_id, doc_rev)` cache so moving the cursor within the same
/// identifier never triggers repeated disk scans. Does not spawn an LSP dwell wake thread.
pub(super) fn apply_local_ctrl_hover(
    state: &mut WorkbenchState,
    hover: PointerHover,
    set_cursor: fn(&mut WorkbenchState, CursorIcon),
    teardown_if_active: fn(&mut WorkbenchState) -> bool,
) -> bool {
    if !is_locally_resolvable(state, &hover) {
        return teardown_if_active(state);
    }
    let changed = state.lsp_bridge.set_pointer_hover(hover);
    set_cursor(state, CursorIcon::Pointer);
    changed
}

/// Returns whether `hover` resolves via `local_def`, caching results per document revision.
fn is_locally_resolvable(state: &WorkbenchState, hover: &PointerHover) -> bool {
    let Ok(controller) = state.controller.try_borrow() else {
        return false;
    };
    let Some(view_id) = controller.active_view_id().map(|id| id.raw()) else {
        return false;
    };
    let Some((_, doc_rev)) = controller.active_document_identity() else {
        return false;
    };
    let scope = (view_id, doc_rev);
    let key = CacheKey {
        view_id,
        doc_rev,
        start: hover.start,
        end: hover.end,
    };

    if let Some(cached) = LOCAL_HOVER_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.scope != scope {
            cache.scope = scope;
            cache.entries.clear();
            cache.last_miss_probe = None;
        }
        cache.entries.get(&key).copied()
    }) {
        return cached;
    }

    // Lightly rate-limit uncached probes while sweeping across many words with Ctrl held.
    let now = Instant::now();
    let throttled = LOCAL_HOVER_CACHE.with(|cell| {
        let cache = cell.borrow();
        cache
            .last_miss_probe
            .is_some_and(|prev| now.duration_since(prev) < RETRY_INTERVAL)
    });
    if throttled && cfg!(not(test)) {
        return false;
    }

    #[cfg(test)]
    LOCAL_PROBE_COUNT.with(|count| count.set(count.get() + 1));

    let resolvable = !crate::workbench_app::controller::lsp::local_def::resolve_for_controller(
        &controller,
        hover.start,
    )
    .is_empty();

    LOCAL_HOVER_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.scope == scope {
            if cache.entries.len() >= MAX_CACHE_ENTRIES {
                cache.entries.clear();
            }
            cache.entries.insert(key, resolvable);
            cache.last_miss_probe = Some(now);
        }
    });
    resolvable
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use kpui::host::{HostCapabilities, RuntimeHost};
    use kpui::platform::{MockPlatformHost, PlatformCommand, PlatformEvent, PlatformHost, WindowConfig};
    use kpui::prelude::{CursorIcon, Point, Px, ScaleFactor, Size, WindowId};

    use super::{LOCAL_HOVER_CACHE, LOCAL_PROBE_COUNT, apply_local_ctrl_hover};
    use crate::fixture::host::HitTestHostExt;
    use crate::fixture::create_workbench_runtime_with_settings;
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::input::editor::hover::{set_cursor, teardown_if_active};
    use crate::workbench_app::lsp_bridge::PointerHover;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::shell_state::SettingsState;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    #[derive(Debug)]
    struct HoverTestHost {
        window_id: WindowId,
        viewport: Size<Px>,
        platform: MockPlatformHost,
    }

    impl RuntimeHost for HoverTestHost {
        fn window_id(&self) -> Option<WindowId> {
            Some(self.window_id)
        }
        fn viewport(&self) -> Size<Px> {
            self.viewport
        }
        fn scale_factor(&self) -> ScaleFactor {
            ScaleFactor::STANDARD_1X
        }
        fn platform_host(&mut self) -> Option<&mut dyn PlatformHost> {
            Some(&mut self.platform)
        }
        fn capabilities(&self) -> HostCapabilities {
            HostCapabilities {
                platform_events: true,
                text_shaping: false,
                frame_presentation: false,
            }
        }
    }

    impl HitTestHostExt for HoverTestHost {}

    fn temp_workspace() -> (PathBuf, WorkbenchState) {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode_hover_local_{}_{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let src = "fn helper_target() {}\nfn caller() {\n    helper_target();\n    unknown_sym();\n}\n";
        fs::write(root.join("main.rs"), src).unwrap_or_else(|e| panic!("write failed: {e}"));
        let mut controller =
            KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("workbench init failed: {e}"));
        controller
            .open_file("main.rs")
            .unwrap_or_else(|e| panic!("open failed: {e}"));
        let state = WorkbenchState::new(Rc::new(RefCell::new(controller)), WindowId::INVALID);
        (root, state)
    }

    fn reset_local_hover_state() {
        LOCAL_HOVER_CACHE.with(|cell| {
            let mut cache = cell.borrow_mut();
            cache.scope = (0, 0);
            cache.entries.clear();
            cache.last_miss_probe = None;
        });
        LOCAL_PROBE_COUNT.with(|count| count.set(0));
    }

    #[test]
    fn plain_hover_without_ctrl_performs_zero_local_def_probes() {
        reset_local_hover_state();
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "kode_hover_plain_{}_{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        let src = "fn helper_target() {}\nfn caller() {\n    helper_target();\n}\n";
        fs::write(root.join("main.rs"), src).unwrap_or_else(|e| panic!("write failed: {e}"));

        let viewport = Size::new(Px(1280.0), Px(820.0));
        let mut platform = MockPlatformHost::new();
        let window_id = platform
            .create_window(WindowConfig::new("hover-local-test", viewport))
            .unwrap_or_else(|e| panic!("create_window failed: {e}"));
        let host = HoverTestHost {
            window_id,
            viewport,
            platform: platform.clone(),
        };
        let mut session = create_workbench_runtime_with_settings(
            &crate::workbench_app::WorkbenchSettings::new(),
            SettingsState::default(),
            host,
            &root,
            window_id,
        )
        .unwrap_or_else(|e| panic!("runtime init failed: {e}"));
        session
            .controller
            .borrow_mut()
            .open_file("main.rs")
            .unwrap_or_else(|e| panic!("open failed: {e}"));
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("rebuild failed: {e}"));
        platform.push_event(PlatformEvent::PointerMoved {
            window: window_id,
            position: Point::new(Px(420.0), Px(140.0)),
        });
        platform.push_event(PlatformEvent::WindowDestroyed { window: window_id });
        session
            .runtime
            .run_until_close()
            .unwrap_or_else(|e| panic!("run failed: {e}"));
        let state = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("state failed: {e}"));
        assert_eq!(LOCAL_PROBE_COUNT.with(|c| c.get()), 0);
        assert!(state.0.lsp_bridge.pointer_hover().is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ctrl_hover_sets_pointer_and_underline_for_local_def_without_lsp() {
        reset_local_hover_state();
        let (root, mut state) = temp_workspace();
        let source = "fn helper_target() {}\nfn caller() {\n    helper_target();\n    unknown_sym();\n}\n";
        let call_start = source.rfind("helper_target").unwrap_or_else(|| panic!("call site"));
        let call_end = call_start + "helper_target".len();
        let hover = PointerHover {
            start: call_start as u64,
            end: call_end as u64,
            anchor_x: 100,
            anchor_y: 80,
        };
        assert!(!state.controller.borrow().lsp_supports_definition());
        assert!(apply_local_ctrl_hover(
            &mut state,
            hover.clone(),
            set_cursor,
            teardown_if_active
        ));
        assert_eq!(
            state.lsp_bridge.pointer_hover().map(|h| (h.start, h.end)),
            Some((call_start as u64, call_end as u64))
        );
        assert!(matches!(
            state.pending_commands.last(),
            Some(PlatformCommand::SetCursor {
                cursor: CursorIcon::Pointer,
                ..
            })
        ));
        assert_eq!(LOCAL_PROBE_COUNT.with(|c| c.get()), 1);

        // Moving again inside the same identifier hits the cache without re-scanning.
        let _ = apply_local_ctrl_hover(&mut state, hover, set_cursor, teardown_if_active);
        assert_eq!(LOCAL_PROBE_COUNT.with(|c| c.get()), 1);

        // Non-resolvable identifier clears pointer hover instead of showing a dead link.
        let miss_start = source.find("unknown_sym").unwrap_or_else(|| panic!("miss site"));
        let miss_hover = PointerHover {
            start: miss_start as u64,
            end: (miss_start + "unknown_sym".len()) as u64,
            anchor_x: 100,
            anchor_y: 100,
        };
        assert!(apply_local_ctrl_hover(
            &mut state,
            miss_hover,
            set_cursor,
            teardown_if_active
        ));
        assert!(state.lsp_bridge.pointer_hover().is_none());
        assert!(matches!(
            state.pending_commands.last(),
            Some(PlatformCommand::SetCursor {
                cursor: CursorIcon::Text,
                ..
            })
        ));
        let _ = fs::remove_dir_all(&root);
    }

    fn run_hover_sequence(
        root: &std::path::Path,
        events: Vec<PlatformEvent>,
        code_key: kpui::prelude::NodeKey,
        text_key: kpui::prelude::NodeKey,
    ) -> (u64, Option<CursorIcon>, bool, bool) {
        let viewport = Size::new(Px(1280.0), Px(820.0));
        let mut platform = MockPlatformHost::new();
        let win = platform.create_window(WindowConfig::new("hover-seq", viewport)).unwrap_or_else(|e| panic!("{e}"));
        let host = HoverTestHost { window_id: win, viewport, platform: platform.clone() };
        let mut session = create_workbench_runtime_with_settings(
            &crate::workbench_app::WorkbenchSettings::new(),
            SettingsState::default(),
            host,
            root,
            win,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        session.controller.borrow_mut().open_file("main.rs").unwrap_or_else(|e| panic!("{e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
        for ev in events {
            let rewritten = match ev {
                PlatformEvent::PointerMoved { position, .. } => PlatformEvent::PointerMoved { window: win, position },
                PlatformEvent::KeyInput { virtual_key, pressed, modifiers, .. } => {
                    PlatformEvent::KeyInput { window: win, virtual_key, pressed, modifiers }
                }
                other => other,
            };
            platform.push_event(rewritten);
        }
        platform.push_event(PlatformEvent::WindowDestroyed { window: win });
        let _ = session.runtime.run_until_close();
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let sig = crate::workbench_app::messages::impact::ImpactSnapshot::capture(&st.0).hover_link_sig;
        let has_ptr = st.0.lsp_bridge.pointer_hover().is_some();
        let slots = session.runtime.kernel().committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("editor slots"));
        let cursor = slots.iter().find(|s| s.key == code_key)
            .and_then(|s| session.runtime.style_table().get(s.style).ok())
            .and_then(|e| e.cursor());
        let has_ul = slots.iter().position(|s| s.key == text_key).is_some_and(|idx| {
            session.runtime.kernel().committed_text_highlights(session.scopes.editor, idx as u32).unwrap_or(&[])
                .iter().any(|h| h.kind() == kpui::prelude::TextHighlightKind::Underline && h.start_byte() == 4 && h.end_byte() == 17)
        });
        (sig, cursor, has_ptr, has_ul)
    }

    #[test]
    fn ctrl_press_and_release_toggle_hover_underline_cursor_and_editor_invalidation() {
        use crate::workbench_app::messages::impact::{ImpactSnapshot, diff_impact_snapshots};
        use crate::workbench_app::regions::RegionMask;
        use kpui::prelude::NodeKey;
        reset_local_hover_state();
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("kode_hover_ctrl_toggle_{}_{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        fs::write(root.join("main.rs"), "fn helper_target() {}\nfn caller() {\n    helper_target();\n}\n")
            .unwrap_or_else(|e| panic!("write failed: {e}"));

        let viewport = Size::new(Px(1280.0), Px(820.0));
        let mut platform = MockPlatformHost::new();
        let win = platform.create_window(WindowConfig::new("hover-geom", viewport)).unwrap_or_else(|e| panic!("{e}"));
        let host = HoverTestHost { window_id: win, viewport, platform: platform.clone() };
        let mut session = create_workbench_runtime_with_settings(
            &crate::workbench_app::WorkbenchSettings::new(),
            SettingsState::default(),
            host,
            &root,
            win,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        session.controller.borrow_mut().open_file("main.rs").unwrap_or_else(|e| panic!("{e}"));
        session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));
        let row3 = kode_editor::visual_row_node_key(NodeKey::from_str("kode/editor/surface").child(10), 3, 0);
        let (code_key, text_key) = (row3.child(3), row3.child(4));
        let state = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let (scopes, palette) = (session.scopes.all(), state.0.shell.theme.palette());
        let input = kpui::runtime::CommittedFrameInput::new(
            session.runtime.kernel(), &scopes, session.runtime.style_table(), &palette, viewport, ScaleFactor::STANDARD_1X,
        );
        let snap = kpui::runtime::FramePipeline::default().project_snapshot(&input).unwrap_or_else(|e| panic!("{e}"));
        let slots = session.runtime.kernel().committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("slots"));
        let idx = slots.iter().position(|s| s.key == code_key).unwrap_or_else(|| panic!("row3 code_layer"));
        let nid = session.runtime.kernel().committed_scope_node_id(session.scopes.editor, idx).unwrap_or_else(|| panic!("nid"));
        let rect = snap.snapped_bounds().iter().find(|(id, _)| *id == nid).map(|(_, r)| *r).unwrap_or_else(|| panic!("rect"));
        let cell_w = crate::workbench_app::font_metrics::TextMetrics::for_font_size(f32::from(SettingsState::default().font_size.max(8))).cell_width_px();
        let target_pt = Point::new(Px(rect.origin.x.0 as f32 + 6.0 + cell_w * 7.0), Px(rect.origin.y.0 as f32 + rect.size.height.0 as f32 * 0.5));
        let base_snap = ImpactSnapshot::capture(&state.0);

        let moved = PlatformEvent::PointerMoved { window: WindowId::INVALID, position: target_pt };
        let ctrl_down = PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x11, pressed: true, modifiers: 2 };
        let ctrl_up = PlatformEvent::KeyInput { window: WindowId::INVALID, virtual_key: 0x11, pressed: false, modifiers: 0 };

        let (plain_sig, plain_cur, plain_ptr, plain_ul) = run_hover_sequence(&root, vec![moved.clone()], code_key, text_key);
        assert_eq!((plain_sig, plain_cur, plain_ptr, plain_ul), (0, Some(CursorIcon::Text), false, false));
        assert_eq!(LOCAL_PROBE_COUNT.with(|c| c.get()), 0);

        let (down_sig, down_cur, down_ptr, down_ul) = run_hover_sequence(&root, vec![moved.clone(), ctrl_down.clone()], code_key, text_key);
        assert_ne!(down_sig, 0);
        assert_eq!((down_cur, down_ptr, down_ul), (Some(CursorIcon::Pointer), true, true));
        let mut down_snap = base_snap.clone();
        down_snap.hover_link_sig = down_sig;
        assert!(diff_impact_snapshots(&base_snap, &down_snap).contains(RegionMask::EDITOR));

        let (up_sig, up_cur, up_ptr, up_ul) = run_hover_sequence(&root, vec![moved, ctrl_down, ctrl_up], code_key, text_key);
        assert_eq!((up_sig, up_cur, up_ptr, up_ul), (0, Some(CursorIcon::Text), false, false));
        let mut up_snap = down_snap.clone();
        up_snap.hover_link_sig = up_sig;
        assert!(diff_impact_snapshots(&down_snap, &up_snap).contains(RegionMask::EDITOR));
        let _ = fs::remove_dir_all(&root);
    }
}
