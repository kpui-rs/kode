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
}
