// @author kongweiguang
#![deny(unsafe_code)]

//! Unit, render/accessibility, and end-to-end Undo tests for inline Git merge conflicts.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use kode_core::WorkbenchSettings;
use kode_core::i18n::LocaleId;
use kpui::platform::PlatformEvent;
use kpui::prelude::{HeadlessHost, Point, Px, SemanticRole, Size, WindowId};

use super::*;
use crate::workbench_app::i18n::set_app_locale;
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::regions::RegionMask;
use crate::workbench_app::shell_state::SettingsState;

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

const TWO_CONFLICTS: &str = "\
header
<<<<<<< HEAD
alpha_current();
=======
alpha_incoming();
>>>>>>> feature-a
middle
<<<<<<< HEAD
beta_current();
||||||| base
beta_base();
=======
beta_incoming();
>>>>>>> feature-b
footer
";

#[derive(Debug)]
struct OneShotHost {
    inner: HeadlessHost,
    events: VecDeque<PlatformEvent>,
}

impl kpui::host::RuntimeHost for OneShotHost {
    fn window_id(&self) -> Option<WindowId> {
        self.inner.window_id()
    }

    fn viewport(&self) -> Size<Px> {
        self.inner.viewport()
    }

    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        self.inner.scale_factor()
    }

    fn capabilities(&self) -> kpui::host::HostCapabilities {
        self.inner.capabilities()
    }

    fn next_event(&mut self) -> Result<Option<PlatformEvent>, kpui::host::HostError> {
        Ok(self.events.pop_front())
    }
}

impl crate::fixture::host::HitTestHostExt for OneShotHost {}

fn temp_dir(label: &str) -> PathBuf {
    let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "kode-w49-conflict-{label}-{}-{seq}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn create_session(
    dir: &PathBuf,
    file_name: &str,
    content: &str,
) -> crate::fixture::WorkbenchSession<OneShotHost> {
    std::fs::write(dir.join(file_name), content).unwrap_or_else(|e| panic!("write: {e}"));
    let host = OneShotHost {
        inner: HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        events: VecDeque::from([
            PlatformEvent::PointerMoved {
                window: WindowId::INVALID,
                position: Point::new(Px(640.0), Px(20.0)),
            },
            PlatformEvent::WindowDestroyed {
                window: WindowId::INVALID,
            },
        ]),
    };
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &WorkbenchSettings::new().with_font_size_px(14.0),
        SettingsState::default(),
        host,
        dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("runtime: {e}"));
    set_app_locale(LocaleId::EnUs);
    let id = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .paths
        .borrow_mut()
        .intern(file_name);
    session
        .dispatch_message(WorkbenchMsg::OpenFile(id))
        .unwrap_or_else(|e| panic!("open: {e}"));
    session
        .runtime
        .run_until_close()
        .unwrap_or_else(|e| panic!("pump: {e}"));
    session
}

fn editor_buttons(session: &crate::fixture::WorkbenchSession<OneShotHost>) -> Vec<String> {
    let kernel = session.runtime.kernel();
    let Some(slots) = kernel.committed_scope_slots(session.scopes.editor) else {
        return Vec::new();
    };
    slots
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| {
            let (role, name) = kernel.committed_a11y(session.scopes.editor, idx as u32)?;
            (role == SemanticRole::Button).then_some(name.to_owned())
        })
        .collect()
}

fn apply_edit(text: &str, edit: &ConflictResolutionEdit) -> String {
    let mut out = String::with_capacity(text.len() + edit.replacement.len());
    out.push_str(&text[..edit.start_byte]);
    out.push_str(&edit.replacement);
    out.push_str(&text[edit.end_byte..]);
    out
}

#[test]
fn parser_fast_exits_on_clean_files_and_ignores_malformed_markers() {
    assert!(parse_conflict_blocks("fn main() {}\n").is_empty());
    let malformed = "\
let fake = \"<<<<<<<not-a-marker\";
<<<<<<<< eight arrows
=======
>>>>>>> topic
<<<<<<< unclosed
line one
=======
no close marker
<<<<<<< first_unclosed
old
<<<<<<< valid_head
cur
=======
inc
>>>>>>> valid_topic
";
    let blocks = parse_conflict_blocks(malformed);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].id, 0);
    assert_eq!(blocks[0].current_label, "valid_head");
    assert_eq!(blocks[0].incoming_label, "valid_topic");
    assert_eq!(blocks[0].current_text, "cur\n");
    assert_eq!(blocks[0].incoming_text, "inc\n");
}

#[test]
fn parser_handles_two_way_diff3_and_crlf_eof_without_trailing_newline() {
    let blocks = parse_conflict_blocks(TWO_CONFLICTS);
    assert_eq!(blocks.len(), 2);

    assert_eq!(blocks[0].id, 0);
    assert_eq!(blocks[0].start_line, 1);
    assert_eq!(blocks[0].base_line, None);
    assert_eq!(blocks[0].sep_line, 3);
    assert_eq!(blocks[0].end_line, 5);
    assert_eq!(blocks[0].current_label, "HEAD");
    assert_eq!(blocks[0].incoming_label, "feature-a");
    assert_eq!(blocks[0].current_text, "alpha_current();\n");
    assert_eq!(blocks[0].incoming_text, "alpha_incoming();\n");

    assert_eq!(blocks[1].id, 1);
    assert_eq!(blocks[1].start_line, 7);
    assert_eq!(blocks[1].base_line, Some(9));
    assert_eq!(blocks[1].sep_line, 11);
    assert_eq!(blocks[1].end_line, 13);
    assert_eq!(blocks[1].current_text, "beta_current();\n");
    assert_eq!(blocks[1].incoming_text, "beta_incoming();\n");

    let cur = resolve_conflict_edit(TWO_CONFLICTS, 1, ConflictChoice::Current)
        .unwrap_or_else(|| panic!("expected diff3 edit"));
    assert!(!cur.replacement.contains("beta_base"));
    assert_eq!(cur.replacement, "beta_current();\n");

    let both = resolve_conflict_edit(TWO_CONFLICTS, 1, ConflictChoice::Both)
        .unwrap_or_else(|| panic!("expected both edit"));
    assert_eq!(both.replacement, "beta_current();\nbeta_incoming();\n");

    let crlf_eof = "a\r\n<<<<<<< HEAD\r\ncur\r\n=======\r\ninc\r\n>>>>>>> topic";
    let edit = resolve_conflict_edit(crlf_eof, 0, ConflictChoice::Incoming)
        .unwrap_or_else(|| panic!("expected crlf edit"));
    assert_eq!(apply_edit(crlf_eof, &edit), "a\r\ninc");
}

#[test]
fn pack_unpack_roundtrips_block_id_and_start_line_targets() {
    let by_id = pack_conflict_action(7, ConflictChoice::Incoming);
    assert_eq!(
        unpack_resolve_target(by_id),
        Some((MergeConflictTarget::BlockId(7), ConflictChoice::Incoming))
    );
    let by_line = pack_resolve_target(MergeConflictTarget::StartLine(42), ConflictChoice::Both);
    assert_eq!(
        unpack_resolve_target(by_line),
        Some((MergeConflictTarget::StartLine(42), ConflictChoice::Both))
    );
    assert_eq!(unpack_resolve_target(3), None);
}

#[test]
fn render_emits_a11y_conflict_buttons_and_stays_silent_on_clean_file() {
    let clean_dir = temp_dir("clean-render");
    let clean_session = create_session(&clean_dir, "clean.rs", "fn main() {}\n");
    let clean_buttons = editor_buttons(&clean_session);
    assert!(
        !clean_buttons.iter().any(|name| name.contains("Accept Current")),
        "clean file emitted unexpected conflict buttons: {clean_buttons:?}"
    );
    let _ = std::fs::remove_dir_all(&clean_dir);

    let conflict_dir = temp_dir("conflict-render");
    let conflict_session = create_session(&conflict_dir, "merge.rs", TWO_CONFLICTS);
    let buttons = editor_buttons(&conflict_session);
    assert!(buttons.iter().any(|n| n == "Accept Current (Conflict #1)"), "{buttons:?}");
    assert!(buttons.iter().any(|n| n == "Accept Incoming (Conflict #1)"), "{buttons:?}");
    assert!(buttons.iter().any(|n| n == "Accept Both (Conflict #1)"), "{buttons:?}");
    assert!(buttons.iter().any(|n| n == "Accept Current (Conflict #2)"), "{buttons:?}");
    let _ = std::fs::remove_dir_all(&conflict_dir);
}

#[test]
fn resolving_second_conflict_leaves_first_intact_toasts_and_undoes_bit_for_bit() {
    let dir = temp_dir("e2e-two-conflicts");
    let mut session = create_session(&dir, "merge.rs", TWO_CONFLICTS);
    let packed = pack_conflict_action(1, ConflictChoice::Incoming);
    let msg = WorkbenchMsg::ResolveMergeConflict(packed);

    // Impact mask must include EDITOR, STATUS, and LEFT so live UI updates immediately.
    let before = crate::workbench_app::messages::impact::ImpactSnapshot::capture(
        &session.runtime.state().unwrap_or_else(|e| panic!("state: {e}")).0,
    );
    session
        .dispatch_message(msg.clone())
        .unwrap_or_else(|e| panic!("resolve: {e}"));
    let after_state = session.runtime.state().unwrap_or_else(|e| panic!("state: {e}"));
    let after = crate::workbench_app::messages::impact::ImpactSnapshot::capture(&after_state.0);
    let mask = crate::workbench_app::messages::impact::classify_message_impact(&msg, &before, &after);
    assert!(mask.contains(RegionMask::EDITOR), "missing EDITOR in {mask:?}");
    assert!(mask.contains(RegionMask::STATUS), "missing STATUS in {mask:?}");
    assert!(mask.contains(RegionMask::LEFT), "missing LEFT in {mask:?}");

    let toasts = after_state.0.shell.notifications.filtered_history();
    assert!(
        toasts.iter().any(|t| {
            t.severity == ToastSeverity::Success
                && (t.title.contains("Accept Incoming") || t.body.contains("Accept Incoming"))
        }),
        "expected success toast, got: {toasts:?}"
    );
    let resolved = after_state
        .0
        .controller
        .borrow()
        .active_document_snapshot()
        .map(|(text, _)| text)
        .unwrap_or_default();
    let expected = "\
header
<<<<<<< HEAD
alpha_current();
=======
alpha_incoming();
>>>>>>> feature-a
middle
beta_incoming();
footer
";
    assert_eq!(resolved, expected);

    let undone_ok = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .controller
        .borrow_mut()
        .undo_active()
        .unwrap_or_else(|e| panic!("undo: {e}"));
    assert!(undone_ok, "single undo must revert conflict resolution");
    let restored = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .controller
        .borrow()
        .active_document_snapshot()
        .map(|(text, _)| text)
        .unwrap_or_default();
    assert_eq!(restored, TWO_CONFLICTS);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn start_line_target_resolves_second_conflict_even_when_addressed_by_line() {
    let dir = temp_dir("e2e-start-line");
    let mut session = create_session(&dir, "merge.rs", TWO_CONFLICTS);
    let packed = pack_resolve_target(MergeConflictTarget::StartLine(7), ConflictChoice::Current);
    session
        .dispatch_message(WorkbenchMsg::ResolveMergeConflict(packed))
        .unwrap_or_else(|e| panic!("resolve by line: {e}"));
    let text = session
        .runtime
        .state()
        .unwrap_or_else(|e| panic!("state: {e}"))
        .0
        .controller
        .borrow()
        .active_document_snapshot()
        .map(|(t, _)| t)
        .unwrap_or_default();
    assert!(text.contains("alpha_current();"));
    assert!(text.contains("alpha_incoming();"));
    assert!(text.contains("beta_current();"));
    assert!(!text.contains("beta_base();"));
    assert!(!text.contains("beta_incoming();"));
    let _ = std::fs::remove_dir_all(&dir);
}
