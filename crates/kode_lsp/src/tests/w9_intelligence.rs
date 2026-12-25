// @author kongweiguang
#![cfg(test)]

//! Unit tests for Wave 9 trust-gated discovery, 5-tuple fencing, diagnostics, and status pill.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::services::{DocumentId, WorkspaceTrust};
use serde_json::json;

use crate::{
    AnalysisStamp, Diagnostic, DiagnosticUnderlineKind, DiagnosticsParams, DiagnosticsStore,
    DiscoverySource, FencedValue, LspLaunchDecision, LspPillInput, LspPillKind, LspServerConfig,
    LspStatusPill, LspTrustGate, PositionEncodingKind, RequestFence, RequestFenceTracker,
    RequestSlot, StaleField, StampedDiagnostics, diagnostics_at_position,
    discover_lsp_servers_in_path, project_document_diagnostic_spans, project_line_diagnostic_spans,
};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = env::temp_dir().join(format!("kode_w9_lsp_{tag}_{nanos}"));
    let _ = fs::create_dir_all(&dir);
    dir
}

pub(super) fn sample_diagnostics(
    source: &str,
    raw_diags: Vec<serde_json::Value>,
) -> Vec<Diagnostic> {
    let stamp = AnalysisStamp::new(
        DocumentId::new(1),
        1,
        1,
        1,
        1,
        1,
        PositionEncodingKind::Utf8,
    );
    let store = DiagnosticsStore::default();
    let notif = StampedDiagnostics {
        stamp,
        params: DiagnosticsParams {
            uri: "file:///main.rs".into(),
            version: Some(1),
            diagnostics: raw_diags,
        },
    };
    let ok = store
        .publish(&notif, stamp, "file:///main.rs", 1, source)
        .unwrap_or(false);
    assert!(ok, "sample diagnostics must publish cleanly");
    store
        .snapshot(DocumentId::new(1), stamp)
        .map(|(_, diags, _)| diags)
        .unwrap_or_default()
}

#[test]
fn trust_gated_discovery_blocks_untrusted_and_path_swaps() {
    let dir = unique_temp_dir("discovery");
    let exe_name = if cfg!(windows) {
        "rust-analyzer.exe"
    } else {
        "rust-analyzer"
    };
    let fake_ra = dir.join(exe_name);
    let custom_ra = dir.join("custom-ra.bin");
    let _ = fs::write(&fake_ra, b"stub");
    let _ = fs::write(&custom_ra, b"stub");

    let path_var = env::join_paths([dir.as_path()]).unwrap_or_default();
    let discovered = discover_lsp_servers_in_path(Some(&path_var), &[]);
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].server_name, "rust-analyzer");
    assert_eq!(discovered[0].source, DiscoverySource::PathLookup);
    assert_eq!(discovered[0].resolved_path, fake_ra);

    let custom_cfg = vec![
        LspServerConfig::new("rust-analyzer", custom_ra.to_string_lossy().as_ref())
            .with_args(vec!["--stdio".into()])
            .with_languages(vec!["rust".into()]),
    ];
    let overridden = discover_lsp_servers_in_path(Some(&path_var), &custom_cfg);
    assert_eq!(overridden.len(), 1);
    assert_eq!(overridden[0].source, DiscoverySource::ConfigOverride);
    assert_eq!(overridden[0].resolved_path, custom_ra);

    let workspace = PathBuf::from("/workspace/demo");
    let mut gate = LspTrustGate::new(WorkspaceTrust::Untrusted);
    let untrusted = gate.authorize_spawn(&discovered[0], &workspace);
    assert!(matches!(
        untrusted,
        LspLaunchDecision::WorkspaceUntrusted(ref prompt)
            if prompt.server_name == "rust-analyzer"
                && prompt.resolved_path == fake_ra
                && prompt.workspace_root == workspace
    ));

    gate.set_trust(WorkspaceTrust::Trusted);
    let prompt = match gate.authorize_spawn(&discovered[0], &workspace) {
        LspLaunchDecision::NeedsConsent(p) => p,
        other => panic!("expected NeedsConsent, got {other:?}"),
    };
    assert_eq!(prompt.resolved_path, fake_ra);

    gate.grant_consent(&prompt);
    assert!(matches!(
        gate.authorize_spawn(&discovered[0], &workspace),
        LspLaunchDecision::Allowed(_)
    ));

    // Swapping the binary path invalidates consent immediately.
    assert!(matches!(
        gate.authorize_spawn(&overridden[0], &workspace),
        LspLaunchDecision::NeedsConsent(p) if p.resolved_path == custom_ra
    ));

    // Revoking trust clears saved approvals immediately.
    gate.set_trust(WorkspaceTrust::Untrusted);
    assert!(matches!(
        gate.authorize_spawn(&discovered[0], &workspace),
        LspLaunchDecision::WorkspaceUntrusted(_)
    ));
    gate.set_trust(WorkspaceTrust::Trusted);
    assert!(matches!(
        gate.authorize_spawn(&discovered[0], &workspace),
        LspLaunchDecision::NeedsConsent(_)
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn five_tuple_fence_rejects_every_stale_field_and_accepts_exact_match() {
    let active = RequestFence::new(2, 3, "file:///a.rs", 7, 11);
    assert_eq!(active.validate_against(&active), Ok(()));
    assert_eq!(
        RequestFence::new(1, 3, "file:///a.rs", 7, 11).validate_against(&active),
        Err(StaleField::WorkspaceGen)
    );
    assert_eq!(
        RequestFence::new(2, 2, "file:///a.rs", 7, 11).validate_against(&active),
        Err(StaleField::ServerGen)
    );
    assert_eq!(
        RequestFence::new(2, 3, "file:///b.rs", 7, 11).validate_against(&active),
        Err(StaleField::Uri)
    );
    assert_eq!(
        RequestFence::new(2, 3, "file:///a.rs", 6, 11).validate_against(&active),
        Err(StaleField::Version)
    );
    assert_eq!(
        RequestFence::new(2, 3, "file:///a.rs", 7, 10).validate_against(&active),
        Err(StaleField::ReqId)
    );

    let mut tracker = RequestFenceTracker::new();
    tracker.set_active_document("file:///lib.rs", 1);
    let r1 = tracker.begin_request(RequestSlot::Hover);
    let r2 = tracker.begin_request(RequestSlot::Hover);
    assert_eq!(
        tracker.accept(RequestSlot::Hover, FencedValue::new(r1, "old")),
        Err(StaleField::ReqId)
    );
    assert_eq!(
        tracker.accept(RequestSlot::Hover, FencedValue::new(r2.clone(), "fresh")),
        Ok("fresh")
    );

    tracker.set_active_document("file:///lib.rs", 2);
    assert_eq!(
        tracker.accept(RequestSlot::Hover, FencedValue::new(r2, "stale")),
        Err(StaleField::Version)
    );

    let r3 = tracker.begin_request(RequestSlot::Completion);
    tracker.set_server_generation(2);
    assert_eq!(
        tracker.accept(RequestSlot::Completion, FencedValue::new(r3, "stale")),
        Err(StaleField::ReqId)
    );

    let r4 = tracker.begin_request(RequestSlot::Definition);
    assert_eq!(tracker.bump_workspace(), 2);
    assert_eq!(
        tracker.validate(RequestSlot::Definition, &r4),
        Err(StaleField::ReqId)
    );
}

#[test]
fn diagnostic_spans_and_position_lookup_respect_priority_and_utf8() {
    let source = "let x = 你好;\nlet y = bad;\n";
    let diags = sample_diagnostics(
        source,
        vec![
            json!({
                "range": { "start": { "line": 0, "character": 8 }, "end": { "line": 0, "character": 14 } },
                "severity": 2,
                "code": "unused_var",
                "message": "warning on unicode token"
            }),
            json!({
                "range": { "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 5 } },
                "severity": 1,
                "code": "E0308",
                "source": "rustc",
                "message": "mismatched types"
            }),
            json!({
                "range": { "start": { "line": 1, "character": 8 }, "end": { "line": 1, "character": 8 } },
                "severity": 1,
                "message": "point error"
            }),
        ],
    );

    let line0 = "let x = 你好;\r";
    let spans = project_line_diagnostic_spans(line0, 0, &diags, 16);
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0].kind, DiagnosticUnderlineKind::Squiggle);
    assert_eq!(&line0[spans[0].start_byte..spans[0].end_byte], "x");
    assert_eq!(spans[1].kind, DiagnosticUnderlineKind::Underline);
    assert_eq!(&line0[spans[1].start_byte..spans[1].end_byte], "你好");

    let capped = project_line_diagnostic_spans(line0, 0, &diags, 1);
    assert_eq!(capped.len(), 1);
    assert_eq!(capped[0].kind, DiagnosticUnderlineKind::Squiggle);

    let doc_spans = project_document_diagnostic_spans(source, &diags, 16);
    assert_eq!(doc_spans.len(), 3);
    let point = &doc_spans[2];
    assert_eq!(point.line, 1);
    assert_eq!(&source[point.start_byte..point.end_byte], "b");

    let at_x = diagnostics_at_position(&diags, 0, 4);
    assert_eq!(at_x.len(), 1);
    assert_eq!(at_x[0].message(), "mismatched types");
    assert!(diagnostics_at_position(&diags, 0, 5).is_empty());
    let at_point = diagnostics_at_position(&diags, 1, 8);
    assert_eq!(at_point.len(), 1);
    assert_eq!(at_point[0].message(), "point error");
}

#[test]
fn status_pill_formats_all_lifecycle_states() {
    let cases = [
        (false, false, false, None, 0, 0, LspPillKind::Untrusted, "statusbar-untrusted", "statusbar-lsp-untrusted-tip"),
        (true, false, false, None, 0, 0, LspPillKind::Idle, "statusbar-lsp-idle", "statusbar-lsp-idle-tip"),
        (true, true, true, None, 0, 0, LspPillKind::Indexing, "statusbar-lsp-indexing", "statusbar-lsp-indexing-tip"),
        (true, true, false, None, 0, 0, LspPillKind::Ready, "statusbar-lsp-ready", "statusbar-lsp-ready-tip"),
        (true, true, false, None, 2, 5, LspPillKind::Issues, "statusbar-lsp-issues", "statusbar-lsp-issues-tip"),
        (true, false, false, Some("exited with code 1"), 0, 0, LspPillKind::Fault, "statusbar-lsp-fault", "statusbar-lsp-fault-tip"),
    ];
    for (trusted, running, indexing, fault, errors, warnings, kind, label_key, tip_key) in cases {
        let pill = LspStatusPill::from_input(LspPillInput {
            trusted,
            running,
            indexing,
            fault,
            server_name: Some("rust-analyzer"),
            errors,
            warnings,
        });
        assert_eq!(pill.kind, kind);
        assert_eq!(pill.label_key, label_key);
        assert_eq!(pill.tooltip_key, tip_key);
        assert_eq!(pill.server_name, "rust-analyzer");
        assert_eq!(pill.fault_reason.as_deref(), fault);
    }
}
