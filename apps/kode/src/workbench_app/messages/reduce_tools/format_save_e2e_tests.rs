// @author kongweiguang
#![deny(unsafe_code)]

//! End-to-end `AppRuntime` + `EventCtx` regression tests for live `compact.json` formatting via
//! `Shift+Alt+F` (both Editor-focused and Explorer-tree-focused), Editor Context Menu
//! `Format Document`, and strict-JSON fallback when an external formatter fails.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, Px, Size, WindowId};

use crate::fixture::create_workbench_runtime_with_settings;
use crate::workbench_app::KodeWorkbench;
use crate::workbench_app::emit::overlays::context_menu::EditorContextAction;
use crate::workbench_app::f1_single_editor_tests::harness::{CellTextBackend, ShapedQueueHost};
use crate::workbench_app::messages::{WorkbenchMsg, WorkbenchState};
use crate::workbench_app::services::format_service::ExternalFormatResult;
use crate::workbench_app::services::notifications::ToastSeverity;
use crate::workbench_app::shell_state::SettingsState;

const COMPACT_JSON: &str = r#"{"a":1,"b":[2,3]}"#;
const EXPECTED_PRETTY_4: &str = "{\n    \"a\": 1,\n    \"b\": [\n        2,\n        3\n    ]\n}\n";
const VK_SHIFT: u32 = 0x10;
const VK_MENU: u32 = 0x12;
const VK_F: u32 = 0x46;
const MOD_SHIFT: u16 = 1;
const MOD_ALT: u16 = 4;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct JsonScratch {
    dir: PathBuf,
}

impl JsonScratch {
    fn new(tag: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kode-w40b-fmt-e2e-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir failed: {e}"));
        fs::write(dir.join("compact.json"), COMPACT_JSON)
            .unwrap_or_else(|e| panic!("write compact.json failed: {e}"));
        fs::write(
            dir.join("settings.jsonc"),
            r#"{"workbench.locale":"en-US","lsp.enabled":false,"editor.tabSize":4}"#,
        )
        .unwrap_or_else(|e| panic!("write settings failed: {e}"));
        Self { dir }
    }
}

impl Drop for JsonScratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn buffer_text(controller: &Rc<RefCell<KodeWorkbench>>) -> String {
    controller
        .borrow()
        .active_tab()
        .and_then(|tab| tab.buffer().read_text().ok())
        .unwrap_or_default()
}

fn key_event(virtual_key: u32, pressed: bool, modifiers: u16) -> PlatformEvent {
    PlatformEvent::KeyInput {
        window: WindowId::INVALID,
        virtual_key,
        pressed,
        modifiers,
    }
}

fn assert_editor_emitted_pretty_json(texts: &[String]) {
    let joined = texts.join("\n");
    assert!(
        joined.contains("\"a\"") && joined.contains("\"b\"") && joined.contains("2,"),
        "expected formatted multi-line JSON tokens in REGION_EDITOR frame, got: {joined:?}"
    );
    assert!(
        !joined.contains(COMPACT_JSON),
        "compact single-line JSON must no longer be rendered after formatting: {joined:?}"
    );
}

fn assert_session_formatted_pretty_json<H: crate::fixture::host::HitTestHostExt>(
    session: &crate::fixture::WorkbenchSession<H>,
    context: &str,
) {
    assert_eq!(
        buffer_text(&session.controller),
        EXPECTED_PRETTY_4,
        "{context} must format compact.json"
    );
    let counts = session.emit_counters.snapshot();
    assert!(
        counts.editor > 0,
        "REGION_EDITOR must invalidate and re-emit after {context} (counts={counts:?})"
    );
    let editor_scope = session.scopes.editor;
    let texts: Vec<String> = session
        .runtime
        .kernel()
        .committed_scope_slots(editor_scope)
        .map_or_else(Vec::new, |slots| {
            slots
                .iter()
                .filter_map(|slot| {
                    session
                        .runtime
                        .kernel()
                        .committed_text(editor_scope, slot)
                        .map(str::to_string)
                })
                .collect()
        });
    assert_editor_emitted_pretty_json(&texts);
    let st = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"));
    let (toasts, _) = st.0.shell.notifications.visible_toasts();
    assert!(
        toasts.iter().any(|t| {
            t.severity == ToastSeverity::Success && t.body.contains("Formatted compact.json")
        }),
        "expected Success toast 'Formatted compact.json' after {context}, got {toasts:?}"
    );
}

fn open_json_session<H: crate::fixture::host::HitTestHostExt>(
    scratch: &JsonScratch,
    host: H,
) -> crate::fixture::WorkbenchSession<H> {
    let settings = SettingsState::load_from_startup_path(&scratch.dir.join("settings.jsonc"));
    let mut session = create_workbench_runtime_with_settings(
        &WorkbenchSettings::new(),
        settings,
        host,
        &scratch.dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("session init failed: {e}"));
    session
        .controller
        .borrow_mut()
        .open_file("compact.json")
        .unwrap_or_else(|e| panic!("open compact.json failed: {e}"));
    session
        .build_initial_frame()
        .unwrap_or_else(|e| panic!("initial frame failed: {e}"));
    session
}

#[test]
fn shift_alt_f_formats_compact_json_e2e_with_editor_or_explorer_focus() {
    for explorer_focused in [false, true] {
        let tag = if explorer_focused {
            "shift-alt-f-explorer"
        } else {
            "shift-alt-f-editor"
        };
        let scratch = JsonScratch::new(tag);
        let queue = Rc::new(RefCell::new(VecDeque::new()));
        let host = ShapedQueueHost::new(
            Rc::clone(&queue),
            Size::new(Px(1440.0), Px(900.0)),
            CellTextBackend,
        );
        let mut session = open_json_session(&scratch, host);
        if explorer_focused {
            let compact_id = session
                .runtime
                .state()
                .unwrap_or_else(|e| panic!("state: {e}"))
                .0
                .paths
                .borrow_mut()
                .intern("compact.json");
            let click = crate::workbench_app::messages::explorer_drag::encode_row_click(compact_id, false);
            session
                .dispatch_message(WorkbenchMsg::ExplorerDrag(click))
                .unwrap_or_else(|e| panic!("explorer single-click failed: {e}"));
            assert!(
                session
                    .runtime
                    .state()
                    .unwrap_or_else(|e| panic!("state: {e}"))
                    .0
                    .shell
                    .w6
                    .explorer_tree_focused,
                "single-clicking compact.json in Explorer must keep explorer_tree_focused == true"
            );
        } else {
            session
                .dispatch_message(WorkbenchMsg::FocusEditor)
                .unwrap_or_else(|e| panic!("focus editor failed: {e}"));
        }
        session.emit_counters.reset();

        // Dispatch synthetic Shift+Alt+F KeyInput edges through AppRuntime + EventCtx.
        queue.borrow_mut().extend([
            key_event(VK_SHIFT, true, MOD_SHIFT),
            key_event(VK_MENU, true, MOD_SHIFT | MOD_ALT),
            key_event(VK_F, true, MOD_SHIFT | MOD_ALT),
            key_event(VK_F, false, MOD_SHIFT | MOD_ALT),
            key_event(VK_MENU, false, MOD_SHIFT),
            key_event(VK_SHIFT, false, 0),
            PlatformEvent::WindowDestroyed {
                window: WindowId::INVALID,
            },
        ]);
        session
            .runtime
            .run_until_close()
            .unwrap_or_else(|e| panic!("event pump failed: {e}"));
        session
            .runtime
            .rebuild_frame()
            .unwrap_or_else(|e| panic!("frame rebuild after events failed: {e}"));

        assert_session_formatted_pretty_json(
            &session,
            &format!("Shift+Alt+F (explorer_focused={explorer_focused})"),
        );
    }
}

#[test]
fn editor_context_menu_format_document_formats_compact_json_e2e() {
    let scratch = JsonScratch::new("ctx-menu");
    let host = HeadlessHost::new(Size::new(Px(1440.0), Px(900.0)));
    let mut session = open_json_session(&scratch, host);
    session.emit_counters.reset();

    session
        .dispatch_message(WorkbenchMsg::EditorContextAction(
            EditorContextAction::FormatDocument.encode(),
        ))
        .unwrap_or_else(|e| panic!("EditorContextAction::FormatDocument failed: {e}"));

    assert_session_formatted_pretty_json(&session, "Editor context menu Format Document");
}

#[test]
fn external_formatter_failure_or_empty_output_falls_back_to_builtin_json_formatter() {
    for outcome in [
        Err("failed to launch formatter 'prettier': not found".to_owned()),
        Ok(String::new()),
    ] {
        let scratch = JsonScratch::new("ext-fallback");
        let mut wb =
            KodeWorkbench::new(&scratch.dir).unwrap_or_else(|e| panic!("wb init failed: {e}"));
        wb.open_file("compact.json")
            .unwrap_or_else(|e| panic!("open compact.json failed: {e}"));
        let doc_id = wb.active_document_id_raw();
        let (_, base_rev) = wb
            .active_document_snapshot()
            .unwrap_or_else(|| panic!("missing snapshot"));
        let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::INVALID);

        let fallback = ExternalFormatResult {
            job_id: 1,
            doc_id,
            base_rev,
            source: COMPACT_JSON.to_owned(),
            outcome,
        };
        assert!(super::apply_external_format_result(&mut state, fallback));

        assert_eq!(
            buffer_text(&state.controller),
            EXPECTED_PRETTY_4,
            "strict .json must fall back cleanly to built-in formatter on external failure/empty output"
        );
        let (toasts, _) = state.shell.notifications.visible_toasts();
        assert!(
            toasts.iter().any(|t| {
                t.severity == ToastSeverity::Success && t.body.contains("Formatted compact.json")
            }),
            "expected Success toast after built-in JSON fallback, got {toasts:?}"
        );
    }
}
