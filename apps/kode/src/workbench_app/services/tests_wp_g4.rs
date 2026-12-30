// @author kongweiguang
#![deny(unsafe_code)]

//! Wave G / WP-G4 §7.1 deterministic regression tests for Notifications, `OutputHub`,
//! unlimited Problems filtering, unified `460px` `ModalDialog`, and zero-bypass `PluginHost` GUI.

use kode_core::services::GrantCapability;
use kode_git::GitConsoleEntry;
use kpui::ext::{CapabilityPolicy, SPEC_FLAG_FULL_SNAPSHOT, SpecChunkHeader, SpecNodeRecordV1};

use super::notifications::{
    MAX_NOTIFICATION_HISTORY, MAX_VISIBLE_TOASTS, NotificationRequest, NotificationStore,
    TOAST_INFO_EXPIRE_MS, ToastAction, ToastSeverity,
};
use super::output::{
    MAX_OUTPUT_LINE_BYTES, OUTPUT_CHANNEL_CAPACITY, OutputChannel, OutputHub, OutputLevel,
    TRUNCATED_SUFFIX,
};
use crate::workbench_app::emit::bottom::problems::ProblemsPanelState;
use crate::workbench_app::emit::overlays::modal_dialog::{ModalDialogState, ModalField};
use crate::workbench_app::emit::overlays::plugin_consent::{
    MAX_PLUGIN_FRAMES_PER_TICK, PluginGuiState, PluginPanelStatus,
};
use crate::workbench_app::lsp::ProblemItemView;

fn req(
    progress_key: Option<&str>,
    severity: ToastSeverity,
    title: &str,
    body: &str,
    progress: Option<f32>,
    actions: Vec<ToastAction>,
) -> NotificationRequest {
    NotificationRequest {
        progress_key: progress_key.map(str::to_owned),
        severity,
        title: title.to_owned(),
        body: body.to_owned(),
        progress,
        actions,
        source: "Test",
    }
}

#[test]
fn notifications_progress_key_coalesces_and_caps_stack() {
    let mut store = NotificationStore::new();
    let first_id = store.push(
        req(Some("git.fetch"), ToastSeverity::Info, "Fetch", "0%", Some(0.0), vec![]),
        1_000,
    );
    for step in 1..10_u32 {
        let same_id = store.push(
            req(
                Some("git.fetch"),
                ToastSeverity::Info,
                "Fetch",
                &format!("{}%", step * 10),
                Some(step as f32 / 10.0),
                vec![],
            ),
            1_000 + u64::from(step) * 50,
        );
        assert_eq!(same_id, first_id);
    }
    // Push 6 distinct notifications -> visible stack capped at 4, overflow == 3 (1 progress + 6).
    for idx in 0..6 {
        store.push(
            req(None, ToastSeverity::Info, "Info", &format!("msg-{idx}"), None, vec![]),
            2_000 + idx,
        );
    }
    let (visible, overflow) = store.visible_toasts();
    assert_eq!(visible.len(), MAX_VISIBLE_TOASTS);
    assert_eq!(overflow, 3);
    assert_eq!(store.history_len(), 7);
    let hover_id = visible[0].id;

    // Sticky Error + hovered toast survive tick expiry; Warning gets 6s TTL.
    let warn_id = store.push(
        req(None, ToastSeverity::Warning, "Warn", "heads up", None, vec![]),
        3_000,
    );
    let err_id = store.push(
        req(None, ToastSeverity::Error, "Err", "boom", None, vec![]),
        3_000,
    );
    store.set_hovered(Some(hover_id));
    let _ = store.tick(3_000 + TOAST_INFO_EXPIRE_MS + 10_000);
    let (after, _) = store.visible_toasts();
    assert!(after.iter().any(|i| i.id == err_id));
    assert!(after.iter().any(|i| i.id == hover_id));
    assert!(!after.iter().any(|i| i.id == warn_id));
    assert!(store.dismiss(err_id));
    store.mark_all_read();
    assert_eq!(store.unread_count(), 0);

    // History drawer ring caps strictly at 200 entries.
    for idx in 0..(MAX_NOTIFICATION_HISTORY + 25) {
        store.push(
            req(None, ToastSeverity::Success, "Ok", &format!("hist-{idx}"), None, vec![]),
            20_000 + idx as u64,
        );
    }
    assert_eq!(store.history_len(), MAX_NOTIFICATION_HISTORY);
    store.clear_history();
    assert_eq!(store.history_len(), 0);
}

#[test]
fn output_hub_routes_six_channels_and_respects_ring_cap() {
    let mut hub = OutputHub::new();
    // Write 25,000 lines into LSP -> capped strictly at 20,000; other channels unaffected.
    for idx in 0..(OUTPUT_CHANNEL_CAPACITY + 5_000) {
        assert!(hub.push(OutputChannel::Lsp, OutputLevel::Info, idx as u64, &format!("lsp-{idx}")));
    }
    assert_eq!(hub.channel_len(OutputChannel::Lsp), OUTPUT_CHANNEL_CAPACITY);
    assert_eq!(hub.channel_len(OutputChannel::Search), 0);
    assert!(hub.push(OutputChannel::System, OutputLevel::Warn, 100, "src/main.rs:12:4 warn"));

    // Oversized 1 MiB single line soft-truncates at 4 KiB + suffix.
    let huge = "x".repeat(1024 * 1024);
    hub.push(OutputChannel::Tasks, OutputLevel::Error, 200, &huge);
    let task_lines = hub.filtered_lines(OutputChannel::Tasks, &[]);
    assert_eq!(task_lines.len(), 1);
    assert!(task_lines[0].message.ends_with(TRUNCATED_SUFFIX));
    assert_eq!(
        task_lines[0].message.len(),
        MAX_OUTPUT_LINE_BYTES + TRUNCATED_SUFFIX.len()
    );

    // OutputChannel::Git is strictly read-only over shared GitConsoleLog (zero duplicate buffer).
    assert!(!hub.push(OutputChannel::Git, OutputLevel::Info, 1, "should reject"));
    let shared_git = vec![GitConsoleEntry {
        timestamp_ms: 42_000,
        repo_name: "kode".to_owned(),
        op_id: 1,
        command_label: "status".to_owned(),
        duration_ms: 12,
        exit_code: Some(0),
        stderr_redacted: String::new(),
    }];
    let git_lines = hub.filtered_lines(OutputChannel::Git, &shared_git);
    assert_eq!(git_lines.len(), 1);
    assert!(git_lines[0].message.contains("status"));
    assert!(hub.copy_channel_text(OutputChannel::Git, &shared_git).contains("status"));
    assert!(!hub.clear_channel(OutputChannel::Git));
    assert!(hub.clear_channel(OutputChannel::Search));
}

#[test]
fn problems_panel_renders_past_16_items_and_filters() {
    let mut items = Vec::new();
    for idx in 0..120_u64 {
        items.push(ProblemItemView {
            path: format!("src/mod_{}.rs", idx % 5),
            line: idx + 1,
            column: 1,
            message: format!("diag-{idx}"),
            is_error: idx % 3 == 0,
            severity: if idx % 3 == 0 {
                crate::workbench_app::lsp::sync::DiagnosticSeverityKind::Error
            } else {
                crate::workbench_app::lsp::sync::DiagnosticSeverityKind::Warning
            },
            source: None,
            code: None,
        });
    }
    let mut state = ProblemsPanelState::new();
    let grouped = state.group_items(&items);
    let total_grouped: usize = grouped.values().map(Vec::len).sum();
    assert_eq!(total_grouped, 120);
    assert!(grouped.values().flatten().any(|p| p.message == "diag-105"));

    // Error-only filter matches exact 40 items (120 / 3).
    state.show_warnings = false;
    let errors_only: usize = state.group_items(&items).values().map(Vec::len).sum();
    assert_eq!(errors_only, 40);
}

fn build_spec_chunk_header(flags: u16, node_count: u32, action_count: u16, string_bytes: u32) -> Vec<u8> {
    let mut header = SpecChunkHeader::full_snapshot(1, node_count, 0, 1, string_bytes, action_count);
    header.flags = flags;
    header.encode_le().to_vec()
}

fn build_valid_single_node_frame() -> Vec<u8> {
    let header = SpecChunkHeader::full_snapshot(1, 1, 0, 1, 0, 0);
    let root = SpecNodeRecordV1::root_container(1);
    let mut bytes = Vec::with_capacity(40 + 32);
    bytes.extend_from_slice(&header.encode_le());
    bytes.extend_from_slice(&root.encode_le());
    bytes
}

#[test]
fn plugin_host_rejects_bad_spec_chunk_and_trips_crash_budget() {
    let mut output = OutputHub::new();
    let policy = CapabilityPolicy::new();
    let mut plugin = PluginGuiState::new(
        "ref.plugin",
        "0.1.0",
        vec![GrantCapability::UiPanel, GrantCapability::WorkspaceFsWrite],
    );

    // Unconsented FsWrite is blocked even before enabling.
    assert!(plugin.check_rpc_capability(GrantCapability::WorkspaceFsWrite, &mut output, 10).is_err());

    // Request enable opens consent modal; deny keeps disabled, approve grants capabilities.
    assert!(!plugin.request_enable(&mut output, 20));
    assert_eq!(plugin.status, PluginPanelStatus::AwaitingConsent);
    plugin.deny_consent(&mut output, 25);
    assert_eq!(plugin.status, PluginPanelStatus::Disabled);
    assert!(!plugin.request_enable(&mut output, 28));
    plugin.approve_consent(&mut output, 30);
    assert_eq!(plugin.status, PluginPanelStatus::Running);
    assert!(plugin.check_rpc_capability(GrantCapability::WorkspaceFsWrite, &mut output, 40).is_ok());

    // flags = 0x0002 (non-canonical) and truncated frames are strictly rejected & audited.
    let bad_flags = build_spec_chunk_header(0x0002, 0, 0, 0);
    assert!(plugin.ingest_spec_chunk(&bad_flags, &policy, &mut output, 50).is_err());
    let truncated = build_spec_chunk_header(SPEC_FLAG_FULL_SNAPSHOT, 1, 0, 0);
    assert!(plugin.ingest_spec_chunk(&truncated, &policy, &mut output, 60).is_err());

    // Valid 1-node snapshot consumes the single per-frame slot; second frame in same tick is deferred.
    assert_eq!(MAX_PLUGIN_FRAMES_PER_TICK, 1);
    let valid = build_valid_single_node_frame();
    assert!(plugin.ingest_spec_chunk(&valid, &policy, &mut output, 70).unwrap().is_some());
    assert!(plugin.ingest_spec_chunk(&valid, &policy, &mut output, 71).unwrap().is_none());
    plugin.begin_frame_tick();

    // 3 crashes trip CircuitBroken and log to Output -> Plugin Host.
    assert_eq!(plugin.record_crash(&mut output, 80), PluginPanelStatus::CrashedBackoff);
    assert_eq!(plugin.record_crash(&mut output, 81), PluginPanelStatus::CrashedBackoff);
    assert_eq!(plugin.record_crash(&mut output, 82), PluginPanelStatus::CircuitBroken);
    let audit = output.filtered_lines(OutputChannel::PluginHost, &[]);
    assert!(audit.len() >= 6);
}

#[test]
fn modal_dialog_traps_tab_focus_and_restores_on_esc() {
    let mut dialog = ModalDialogState {
        title: "New File".to_owned(),
        fields: vec![ModalField {
            label: "Name".to_owned(),
            value: String::new(),
            placeholder: "foo.rs".to_owned(),
        }],
        ..ModalDialogState::default()
    };
    dialog.open_with_focus(Some(77));
    assert_eq!(dialog.focus_slot_count(), 3);
    assert_eq!(dialog.focus_next(), 1);
    assert_eq!(dialog.focus_next(), 2);
    assert_eq!(dialog.focus_next(), 0);
    assert_eq!(dialog.focus_prev(), 2);
    assert_eq!(dialog.close_and_restore_focus(), Some(77));
    assert!(!dialog.open);
}

#[test]
fn persistent_feedback_messages_switch_output_drawer_and_plugin_consent() {
    use std::cell::RefCell;
    use std::num::NonZeroU32;
    use std::rc::Rc;
    use kpui::prelude::WindowId;
    use crate::workbench_app::controller::KodeWorkbench;
    use crate::workbench_app::messages::WorkbenchState;
    use crate::workbench_app::messages::feedback::{FeedbackMsg, reduce_feedback};

    let dir = std::env::temp_dir().join(format!("kode-wp-h6-fb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let wb = KodeWorkbench::new(&dir).unwrap();
    let mut state = WorkbenchState::new(Rc::new(RefCell::new(wb)), WindowId::new(1, NonZeroU32::MIN));

    // OutputHub persists across channel switches & toggles.
    assert_eq!(state.shell.output_hub.active_channel, OutputChannel::Git);
    reduce_feedback(&mut state, FeedbackMsg::SwitchOutputChannel(OutputChannel::PluginHost)).unwrap();
    assert_eq!(state.shell.output_hub.active_channel, OutputChannel::PluginHost);
    reduce_feedback(&mut state, FeedbackMsg::ToggleOutputWrap).unwrap();
    assert!(state.shell.output_hub.word_wrap);

    // Plugin consent flows through real Approve/Deny messages and audits to PluginHost channel.
    reduce_feedback(&mut state, FeedbackMsg::RequestPluginEnable).unwrap();
    assert_eq!(state.shell.plugin_gui.status, PluginPanelStatus::AwaitingConsent);
    assert!(state.shell.plugin_gui.consent_dialog_open);
    reduce_feedback(&mut state, FeedbackMsg::ApprovePluginConsent).unwrap();
    assert_eq!(state.shell.plugin_gui.status, PluginPanelStatus::Running);
    assert!(!state.shell.plugin_gui.consent_dialog_open);
    assert!(!state.shell.output_hub.filtered_lines(OutputChannel::PluginHost, &[]).is_empty());

    // Notifications drawer toggle persists & clears unread.
    state.shell.notifications.bridge_legacy_notice(Some("hello"), 10);
    assert_eq!(state.shell.notifications.unread_count(), 1);
    reduce_feedback(&mut state, FeedbackMsg::ToggleNotificationsDrawer).unwrap();
    assert!(state.shell.notifications.drawer_open);
    assert_eq!(state.shell.notifications.unread_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn load_diff_extras_populates_real_conflict_stages_and_image_bytes() {
    use std::process::Command;
    use crate::workbench_app::git::exec_worker::load_diff_extras;

    let dir = std::env::temp_dir().join(format!("kode-wp-h6-diff-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git").current_dir(&dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "--quiet"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    let img_bytes = vec![137_u8, 80, 78, 71, 13, 10, 26, 10];
    std::fs::write(dir.join("pic.png"), &img_bytes).unwrap();
    std::fs::write(dir.join("conflict.txt"), "base\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "base"]);
    let base_branch = String::from_utf8_lossy(
        &Command::new("git").current_dir(&dir).args(["branch", "--show-current"]).output().unwrap().stdout,
    ).trim().to_owned();
    git(&["checkout", "--quiet", "-b", "other"]);
    std::fs::write(dir.join("conflict.txt"), "incoming\n").unwrap();
    git(&["commit", "--quiet", "-am", "incoming"]);
    git(&["checkout", "--quiet", &base_branch]);
    std::fs::write(dir.join("conflict.txt"), "ours\n").unwrap();
    git(&["commit", "--quiet", "-am", "ours"]);
    let _ = Command::new("git").current_dir(&dir).args(["merge", "other"]).output();

    let img_extras = load_diff_extras(&dir, "pic.png", false);
    assert_eq!(img_extras.left_image_bytes.as_deref(), Some(img_bytes.as_slice()));
    assert_eq!(img_extras.right_image_bytes.as_deref(), Some(img_bytes.as_slice()));

    let conflict_extras = load_diff_extras(&dir, "conflict.txt", true);
    assert_eq!(conflict_extras.conflict_base_text.as_deref(), Some("base\n"));
    assert_eq!(conflict_extras.conflict_current_text.as_deref(), Some("ours\n"));
    assert_eq!(conflict_extras.conflict_incoming_text.as_deref(), Some("incoming\n"));
    let _ = std::fs::remove_dir_all(&dir);
}
