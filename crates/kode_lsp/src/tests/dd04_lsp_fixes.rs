// @author kongweiguang
#![cfg(test)]

//! Regression tests for DD-04: Windows batch LSP discovery, protocol fixes, snippets, and edits.

use std::collections::HashMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use kode_core::services::DocumentId;
use serde_json::{Value, json};

use crate::{
    AnalysisStamp, CompletionEditItem, CompletionEditMode, CompletionSuppressed,
    DiagnosticsParams, DiagnosticsStore, DidSaveParams, DiscoverySource, LspError, LspServerConfig,
    PositionCodec, PositionEncodingKind, ResourceOperation, StampedDiagnostics, Utf8Position,
    Utf8Range, WorkspaceEdit, build_windows_cmd_line, decode_completion_edit_list,
    discover_lsp_servers_in_path, discover_lsp_servers_in_path_with_pathext, expand_snippet,
    expand_snippet_stops, is_windows_batch_file, plan_completion_transaction,
    plan_completion_transaction_with_cursor, servers_for_language,
};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = env::temp_dir().join(format!("kode_dd04_{tag}_{nanos}"));
    fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("temp dir create failed: {e}"));
    dir
}

#[test]
fn dd04_builtin_presets_include_web_lua_bash_and_markdown() {
    for (lang, expected_server) in [
        ("html", "vscode-html-language-server"),
        ("css", "vscode-css-language-server"),
        ("vue", "vue-language-server"),
        ("lua", "lua-language-server"),
        ("bash", "bash-language-server"),
        ("markdown", "marksman"),
    ] {
        let specs = servers_for_language(lang);
        assert!(
            specs.iter().any(|s| s.server_name == expected_server),
            "expected built-in server {expected_server} for language {lang}, got {specs:?}"
        );
    }
}

#[cfg(windows)]
#[test]
fn dd04_windows_discovers_cmd_and_bat_with_pathext_and_override_priority() {
    let dir = unique_temp_dir("cmd_bat");
    let ts_cmd = dir.join("typescript-language-server.cmd");
    let ts_exe = dir.join("typescript-language-server.exe");
    let jdtls_bat = dir.join("jdtls.bat");
    let custom_bat = dir.join("custom-ts.bat");
    for file in [&ts_cmd, &ts_exe, &jdtls_bat, &custom_bat] {
        fs::write(file, b"@echo off\r\n").unwrap_or_else(|e| panic!("write failed: {e}"));
    }

    assert!(is_windows_batch_file(&ts_cmd));
    assert!(is_windows_batch_file(&jdtls_bat));
    assert!(!is_windows_batch_file(&ts_exe));

    let path_var = env::join_paths([dir.as_path()]).unwrap_or_default();
    let exe_first = discover_lsp_servers_in_path_with_pathext(
        Some(&path_var),
        Some(OsStr::new(".EXE;.CMD;.BAT")),
        &[],
    );
    let ts_default = exe_first
        .iter()
        .find(|s| s.server_name == "typescript-language-server")
        .unwrap_or_else(|| panic!("missing typescript-language-server: {exe_first:?}"));
    assert_eq!(ts_default.resolved_path, ts_exe.canonicalize().unwrap_or_else(|e| panic!("{e}")));
    assert!(exe_first.iter().any(|s| s.server_name == "jdtls"));

    let cmd_first = discover_lsp_servers_in_path_with_pathext(
        Some(&path_var),
        Some(OsStr::new(".CMD;.EXE;.BAT")),
        &[],
    );
    let ts_cmd_pick = cmd_first
        .iter()
        .find(|s| s.server_name == "typescript-language-server")
        .unwrap_or_else(|| panic!("missing typescript-language-server"));
    assert_eq!(
        ts_cmd_pick.resolved_path,
        ts_cmd.canonicalize().unwrap_or_else(|e| panic!("{e}"))
    );

    let overridden = discover_lsp_servers_in_path(
        Some(&path_var),
        &[LspServerConfig::new(
            "typescript-language-server",
            custom_bat.to_string_lossy(),
        )],
    );
    let pick = overridden
        .iter()
        .find(|s| s.server_name == "typescript-language-server")
        .unwrap_or_else(|| panic!("override missing"));
    assert_eq!(pick.source, DiscoverySource::ConfigOverride);
    assert_eq!(
        pick.resolved_path,
        custom_bat.canonicalize().unwrap_or_else(|e| panic!("{e}"))
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dd04_windows_cmd_line_quotes_safely_and_rejects_injection_chars() {
    let cmd_path = Path::new(r"\\?\C:\Program Files\Node Tools\ts-ls.cmd");
    let args = vec![
        "--stdio".to_owned(),
        "a b&c|d^e(f)".to_owned(),
        r#"trail\"quote\"#.to_owned(),
    ];
    let line = build_windows_cmd_line(cmd_path, &args)
        .unwrap_or_else(|e| panic!("quoting failed: {e:?}"));
    assert_eq!(
        line,
        r#"""C:\Program Files\Node Tools\ts-ls.cmd" "--stdio" "a b&c|d^e(f)" "trail\\\"quote\\"""#
    );

    assert!(matches!(
        build_windows_cmd_line(Path::new(r"C:\a\s.cmd"), &["bad\narg".to_owned()]),
        Err(LspError::Protocol(_))
    ));
    assert!(matches!(
        build_windows_cmd_line(Path::new(r"C:\a\s.cmd"), &["bad\rarg".to_owned()]),
        Err(LspError::Protocol(_))
    ));
    assert!(matches!(
        build_windows_cmd_line(Path::new(r"C:\a\s.cmd"), &["bad\0arg".to_owned()]),
        Err(LspError::Protocol(_))
    ));
    assert!(matches!(
        build_windows_cmd_line(Path::new(r"C:\a\s.cmd"), &["%COMSPEC%".to_owned()]),
        Err(LspError::Protocol(_))
    ));
}

#[cfg(windows)]
#[test]
fn dd04_windows_batch_shim_spawns_with_spaces_and_special_chars() {
    let dir = unique_temp_dir("cmd spawn space");
    let script = dir.join("fake lsp.cmd");
    // Use `%1 %2` (not `%~1 %~2`) so quotes protecting `a&b` survive cmd.exe batch parsing.
    let body = "@echo off\r\necho %1 %2\r\n";
    fs::write(&script, body).unwrap_or_else(|e| panic!("write failed: {e}"));
    let args = vec!["--stdio".to_owned(), "a&b".to_owned()];
    let mut cmd = crate::build_lsp_command(&script, &args, Some(&dir))
        .unwrap_or_else(|e| panic!("build_lsp_command failed: {e:?}"));
    let output = cmd
        .output()
        .unwrap_or_else(|e| panic!("batch launch failed: {e}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout:?} stderr={stderr:?}");
    assert_eq!(stdout.trim(), "\"--stdio\" \"a&b\"", "stderr={stderr:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dd04_diagnostics_accept_missing_version_and_reject_stale() {
    let stamp = AnalysisStamp::new(
        DocumentId::new(401),
        5,
        1,
        1,
        1,
        1,
        PositionEncodingKind::Utf8,
    );
    let store = DiagnosticsStore::default();
    let make_notif = |version: Option<u64>, msg: &str| StampedDiagnostics {
        stamp,
        params: DiagnosticsParams {
            uri: "file:///main.go".into(),
            version,
            diagnostics: vec![json!({
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } },
                "severity": 1,
                "message": msg
            })],
        },
    };

    assert_eq!(
        store.publish(&make_notif(None, "unversioned"), stamp, "file:///main.go", 5, "package main"),
        Ok(true),
        "version: None diagnostics from gopls/clangd/pyright must be accepted"
    );
    assert_eq!(
        store
            .snapshot(DocumentId::new(401), stamp)
            .map(|(_, d, _)| d[0].message().to_owned()),
        Some("unversioned".to_owned())
    );

    assert_eq!(
        store.publish(&make_notif(Some(4), "stale"), stamp, "file:///main.go", 5, "package main"),
        Ok(false),
        "older version diagnostics must be dropped"
    );
    assert_eq!(
        store.publish(&make_notif(Some(5), "exact"), stamp, "file:///main.go", 5, "package main"),
        Ok(true)
    );
    assert_eq!(
        store
            .snapshot(DocumentId::new(401), stamp)
            .map(|(_, d, _)| d[0].message().to_owned()),
        Some("exact".to_owned())
    );
}

#[test]
fn dd04_did_save_params_places_text_at_top_level() {
    let params = DidSaveParams {
        uri: "file:///example.rs".into(),
        text: Some("fn main() {}".into()),
    };
    let encoded = params.to_value();
    assert_eq!(encoded.get("text").and_then(Value::as_str), Some("fn main() {}"));
    assert!(
        encoded.pointer("/textDocument/text").is_none(),
        "LSP 3.17 forbids nesting text inside textDocument: {encoded}"
    );
    let round_tripped =
        DidSaveParams::from_value(&encoded).unwrap_or_else(|e| panic!("decode failed: {e:?}"));
    assert_eq!(round_tripped.uri, "file:///example.rs");
    assert_eq!(round_tripped.text.as_deref(), Some("fn main() {}"));
}

#[test]
fn dd04_snippet_expansion_handles_choices_nested_escapes_and_caret() {
    let (plain, caret, stops) =
        expand_snippet("let ${1|pub\\,ext,priv|} ${2:name} = \"\\$1\\\\${3:nested ${4:x}}\";$0!");
    assert_eq!(plain, "let pub,ext name = \"$1\\nested x\";!");
    assert_eq!(&plain[stops[0].start..stops[0].end], "pub,ext");
    assert_eq!(&plain[stops[1].start..stops[1].end], "name");
    assert_eq!(&plain[stops[2].start..stops[2].end], "nested x");
    assert_eq!(&plain[stops[3].start..stops[3].end], "x");
    assert_eq!(stops[4].index, 0);
    assert_eq!(caret, stops[4].start);
    assert_eq!(&plain[caret..], "!");

    let (no_zero, end_caret, _) = expand_snippet("fn ${1:f}() {}");
    assert_eq!(no_zero, "fn f() {}");
    assert_eq!(end_caret, no_zero.len());

    let (compat, compat_stops) = expand_snippet_stops("let ${1|a,b|}");
    assert_eq!(compat, "let a");
    assert_eq!(compat_stops.len(), 1);
}

#[test]
fn dd04_completion_insert_text_label_fallback_and_snippet_expansion() {
    let source = "fn main() { let x = fo; }";
    let codec = PositionCodec::new(PositionEncodingKind::Utf8);
    let payload = json!({
        "isIncomplete": true,
        "items": [
            {
                "label": "foo_bar",
                "insertText": "foo_bar(${1:arg})$0",
                "insertTextFormat": 2,
                "filterText": "foo_bar",
                "sortText": "0001",
                "preselect": true,
                "deprecated": true,
                "tags": [1],
                "documentation": { "kind": "markdown", "value": "Calls foo_bar" },
                "command": { "title": "After", "command": "demo.after", "arguments": [1] }
            },
            {
                "label": "foo_label_only"
            }
        ]
    });
    let (incomplete, items): (bool, Vec<CompletionEditItem>) =
        decode_completion_edit_list(&payload, source, codec).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(incomplete);
    assert!(items[0].preselect);
    assert!(items[0].deprecated);
    assert!(items[0].is_snippet());
    assert_eq!(items[0].tags, vec![1]);
    assert_eq!(items[0].sort_text.as_deref(), Some("0001"));
    assert_eq!(items[0].filter_text.as_deref(), Some("foo_bar"));
    assert_eq!(
        items[0].documentation.as_ref().map(|d| d.value()),
        Some("Calls foo_bar")
    );
    assert_eq!(items[0].command.as_ref().map(|c| c.command()), Some("demo.after"));
    assert_eq!(items[0].raw_item.get("label").and_then(Value::as_str), Some("foo_bar"));

    assert!(matches!(
        plan_completion_transaction(source, 1, 1, false, &items[0], CompletionEditMode::Insert),
        Err(CompletionSuppressed::InvalidRange(_))
    ));

    let tx = plan_completion_transaction_with_cursor(
        source,
        1,
        1,
        false,
        &items[0],
        CompletionEditMode::Insert,
        Utf8Position::new(0, 22),
    )
    .unwrap_or_else(|e| panic!("snippet fallback failed: {e:?}"));
    assert_eq!(tx.result_text, "fn main() { let x = foo_bar(arg); }");
    assert_eq!(tx.snippet_tabstops.len(), 2);
    assert_eq!(tx.snippet_caret_offset, Some("foo_bar(arg)".len()));

    let range = Utf8Range::new(Utf8Position::new(0, 20), Utf8Position::new(0, 22))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let label_item = items[1].clone().with_fallback_range(range);
    let label_tx = plan_completion_transaction(
        source,
        1,
        1,
        false,
        &label_item,
        CompletionEditMode::Insert,
    )
    .unwrap_or_else(|e| panic!("label-only fallback failed: {e:?}"));
    assert_eq!(label_tx.result_text, "fn main() { let x = foo_label_only; }");
}

#[test]
fn dd04_workspace_edit_disk_fallback_and_resource_ops() {
    let dir = unique_temp_dir("ws_edit");
    let open_path = dir.join("open.rs");
    let closed_path = dir.join("closed.rs");
    fs::write(&closed_path, "fn old_name() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let open_uri = crate::path_to_canonical_uri(&open_path);
    let closed_uri = crate::path_to_canonical_uri(&closed_path);

    let mut sources = HashMap::new();
    sources.insert(open_uri.clone(), Arc::<str>::from("fn call() { old_name(); }\n"));
    let payload = json!({
        "changes": {
            open_uri: [{
                "range": { "start": { "line": 0, "character": 12 }, "end": { "line": 0, "character": 20 } },
                "newText": "new_name"
            }],
            closed_uri.clone(): [{
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 2 } },
                "newText": "WRONG"
            }]
        },
        "documentChanges": [
            {
                "textDocument": { "uri": closed_uri, "version": 1 },
                "edits": [{
                    "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 11 } },
                    "newText": "new_name"
                }]
            },
            {
                "kind": "create",
                "uri": crate::path_to_canonical_uri(&dir.join("created.rs")),
                "options": { "ignoreIfExists": true }
            }
        ]
    });
    let edit = WorkspaceEdit::from_value_with_roots(
        &payload,
        &sources,
        std::slice::from_ref(&dir),
        PositionCodec::new(PositionEncodingKind::Utf8),
    )
    .unwrap_or_else(|e| panic!("cross-file WorkspaceEdit failed: {e:?}"));
    assert_eq!(edit.documents().len(), 2);
    let closed_doc = edit
        .documents()
        .iter()
        .find(|d| d.uri() == closed_uri)
        .unwrap_or_else(|| panic!("closed doc missing"));
    assert!(closed_doc.from_disk());
    assert!(closed_doc.disk_fingerprint().is_some());
    assert_eq!(
        edit.apply_to_document(&closed_uri, "fn old_name() {}\n")
            .unwrap_or_else(|e| panic!("{e:?}")),
        Some("fn new_name() {}\n".to_owned())
    );
    assert!(matches!(
        edit.resource_operations(),
        [ResourceOperation::Create { ignore_if_exists: true, .. }]
    ));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dd04_workspace_edit_rejects_escape_outside_workspace_root() {
    let dir = unique_temp_dir("ws_root");
    let outside_dir = unique_temp_dir("ws_outside");
    let outside_path = outside_dir.join("secret.rs");
    fs::write(&outside_path, "fn secret() {}\n").unwrap_or_else(|e| panic!("{e}"));
    let outside_uri = crate::path_to_canonical_uri(&outside_path);
    let sources = HashMap::new();
    let escape = json!({
        "changes": {
            outside_uri: [{
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 2 } },
                "newText": "pub fn"
            }]
        }
    });
    assert!(matches!(
        WorkspaceEdit::from_value_with_roots(
            &escape,
            &sources,
            std::slice::from_ref(&dir),
            PositionCodec::new(PositionEncodingKind::Utf8),
        ),
        Err(LspError::Protocol(_))
    ));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside_dir);
}
