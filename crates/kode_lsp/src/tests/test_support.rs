// @author kongweiguang
#![cfg(test)]

//! Shared test fixtures for `kode_lsp` unit and round-trip tests.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::services::DocumentId;

use crate::{
    AnalysisStamp, Diagnostic, DiagnosticsParams, DiagnosticsStore, PositionEncodingKind,
    StampedDiagnostics,
};

/// Creates a unique temporary directory under the OS temp folder for test isolation.
pub(super) fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = env::temp_dir().join(format!("kode_lsp_{tag}_{nanos}"));
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("temp dir create failed: {e}"));
    dir
}

/// Publishes raw LSP diagnostics JSON against `source` and returns the decoded diagnostics.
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
