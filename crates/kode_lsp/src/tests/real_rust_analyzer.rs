// @author kongweiguang
#![deny(unsafe_code)]

//! Live integration test exercising a real `rust-analyzer` stdio session against a temp crate.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_core::services::{CancellationToken, DocumentId};

use crate::{
    DiagnosticsStore, DidChangeParams, DidOpenParams, LspDocumentSnapshot, LspFeatureClient,
    LspSession, LspTransport, StdioTransport, Utf8Position, Utf8Range, path_to_canonical_uri,
};

const GOOD_MAIN: &str = "\
/// Adds two signed 32-bit integers.
fn add(left: i32, right: i32) -> i32 {
    left + right
}

fn main() {
    let sum = add(1, 2);
    let _copy = sum;
    let   spaced=1;
    let _s = spaced;
    let _t = \"hi\".len();
}
";

const BROKEN_MAIN: &str = "\
fn main() {
    let x: i32 = \"not_an_int\";
}
";

/// Locates `rust-analyzer` in `PATH` or `~/.cargo/bin`, returning `None` if absent.
fn find_rust_analyzer() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "rust-analyzer.exe"
    } else {
        "rust-analyzer"
    };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let candidate = PathBuf::from(home).join(".cargo").join("bin").join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Creates a throwaway Cargo crate under `%TEMP%` with RAII cleanup on drop.
struct TempCrate {
    root: PathBuf,
    main_rs: PathBuf,
}

impl TempCrate {
    fn create(src: &str) -> Result<Self, std::io::Error> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("kode_ra_test_{}_{}", std::process::id(), nonce));
        let src_dir = root.join("src");
        fs::create_dir_all(&src_dir)?;
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"ra_probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )?;
        let main_rs = src_dir.join("main.rs");
        fs::write(&main_rs, src)?;
        Ok(Self { root, main_rs })
    }
}

impl Drop for TempCrate {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn find_pos(source: &str, needle: &str, char_offset: usize) -> Utf8Position {
    let idx = source
        .find(needle)
        .unwrap_or_else(|| panic!("needle missing: {needle}"))
        + char_offset;
    let prefix = &source[..idx];
    let line = prefix.bytes().filter(|&b| b == b'\n').count();
    let line_start = prefix.rfind('\n').map_or(0, |p| p + 1);
    Utf8Position::new(line, idx - line_start)
}

fn full_range(source: &str) -> Utf8Range {
    let lines: Vec<&str> = source.split('\n').collect();
    let last_line = lines.len().saturating_sub(1);
    let last_col = lines.last().map_or(0, |l| l.len());
    Utf8Range::new(Utf8Position::new(0, 0), Utf8Position::new(last_line, last_col))
        .unwrap_or_else(|e| panic!("full range failed: {e:?}"))
}

fn wait_for_symbols(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    deadline: Instant,
) -> Vec<crate::LspDocumentSymbol> {
    while Instant::now() < deadline {
        if let Ok(mut req) = client.document_symbols(doc, CancellationToken::default())
            && let Ok(res) = req.recv_timeout(Duration::from_secs(5))
            && let Ok(symbols) = res.into_value_for(doc.stamp())
            && !symbols.is_empty()
        {
            return symbols;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    panic!("rust-analyzer did not return document symbols before deadline");
}

fn wait_for_hover(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    pos: Utf8Position,
    deadline: Instant,
) -> crate::HoverResult {
    while Instant::now() < deadline {
        if let Ok(mut req) = client.hover(doc, pos, CancellationToken::default())
            && let Ok(res) = req.recv_timeout(Duration::from_secs(5))
            && let Ok(hover) = res.into_value_for(doc.stamp())
            && !hover.contents().is_empty()
        {
            return hover;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    panic!("rust-analyzer did not return hover info before deadline");
}

fn wait_for_diagnostics(
    session: &LspSession,
    doc_stamp: crate::AnalysisStamp,
    uri: &str,
    version: u64,
    source: &str,
    deadline: Instant,
) -> usize {
    let store = DiagnosticsStore::default();
    while Instant::now() < deadline {
        while let Ok(Some(notif)) = session.try_diagnostics() {
            let _ = store.publish(&notif, doc_stamp, uri, version, source);
        }
        if let Some((_, diags, _)) = store.snapshot(doc_stamp.document_id, doc_stamp)
            && !diags.is_empty()
        {
            return diags.len();
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    0
}

struct SessionGuard {
    session: Arc<LspSession>,
    transport: Arc<StdioTransport>,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        shutdown_cleanly(&self.session, &self.transport);
    }
}

fn shutdown_cleanly(session: &LspSession, transport: &StdioTransport) {
    if let Ok(mut req) = session.shutdown_request(Duration::from_secs(3)) {
        let _ = req.recv_timeout(Duration::from_secs(3));
    }
    let _ = session.exit_notification();
    transport.shutdown_bounded(Duration::from_secs(2));
}

fn assert_nav_completion_and_hints(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    deadline: Instant,
) {
    let stamp = doc.stamp();
    let call_pos = find_pos(GOOD_MAIN, "add(1, 2)", 1);
    let hover = wait_for_hover(client, doc, call_pos, deadline);
    let hover_text: String = hover
        .contents()
        .iter()
        .map(crate::HoverContent::value)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        hover_text.contains("add") || hover_text.contains("i32"),
        "unexpected hover: {hover_text}"
    );
    let mut defs = Vec::new();
    while Instant::now() < deadline {
        if let Ok(mut req) = client.definition(doc, call_pos, CancellationToken::default())
            && let Ok(res) = req.recv_timeout(Duration::from_secs(5))
            && let Ok(links) = res.into_value_for(stamp)
            && !links.is_empty()
        {
            defs = links;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(
        defs.iter().any(|l| l.target_selection_range().start().line() == 1),
        "expected definition on line 1, got {defs:?}"
    );
    let mut refs = Vec::new();
    while Instant::now() < deadline {
        if let Ok(mut req) = client.references(doc, call_pos, true, CancellationToken::default())
            && let Ok(res) = req.recv_timeout(Duration::from_secs(5))
            && let Ok(links) = res.into_value_for(stamp)
            && links.len() >= 2
        {
            refs = links;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(refs.len() >= 2, "expected >= 2 references, got {refs:?}");
    let mut comps = Vec::new();
    while Instant::now() < deadline {
        if let Ok(mut req) = client.completion(doc, call_pos, CancellationToken::default())
            && let Ok(res) = req.recv_timeout(Duration::from_secs(5))
            && let Ok(items) = res.into_value_for(stamp)
            && items.iter().any(|c| c.label().contains("add"))
        {
            comps = items;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(comps.iter().any(|c| c.label().contains("add")), "expected add completion");
    let hints = client
        .inlay_hints(doc, full_range(GOOD_MAIN), CancellationToken::default())
        .and_then(|mut r| r.recv_timeout(Duration::from_secs(10)))
        .and_then(|r| r.into_value_for(stamp))
        .unwrap_or_else(|e| panic!("inlay hints failed: {e:?}"));
    assert!(!hints.is_empty(), "expected non-empty inlay hints from rust-analyzer");
}

fn assert_sig_symbols_and_actions(
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    deadline: Instant,
) {
    let stamp = doc.stamp();
    let call_pos = find_pos(GOOD_MAIN, "add(1, 2)", 1);
    let sig_pos = find_pos(GOOD_MAIN, "add(1, 2)", 4);
    let sig_help = client
        .signature_help(doc, sig_pos, CancellationToken::default())
        .and_then(|mut r| r.recv_timeout(Duration::from_secs(10)))
        .and_then(|r| r.into_value_for(stamp))
        .unwrap_or_else(|e| panic!("signatureHelp failed: {e:?}"));
    assert!(
        sig_help.signatures.iter().any(|s| s.contains("left") && s.contains("right")),
        "expected add signature with left/right params, got {sig_help:?}"
    );
    let mut ws_syms = Vec::new();
    while Instant::now() < deadline {
        if let Ok(mut req) = client.workspace_symbols(doc, "add", CancellationToken::default())
            && let Ok(res) = req.recv_timeout(Duration::from_secs(5))
            && let Ok(items) = res.into_value_for(stamp)
            && items.iter().any(|s| s.name == "add")
        {
            ws_syms = items;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(
        ws_syms.iter().any(|s| s.name == "add" && s.line >= 1),
        "expected workspace symbol 'add', got {ws_syms:?}"
    );
    let action_range = Utf8Range::new(call_pos, call_pos)
        .unwrap_or_else(|e| panic!("action range failed: {e:?}"));
    let actions = client
        .code_actions(doc, action_range, CancellationToken::default())
        .and_then(|mut r| r.recv_timeout(Duration::from_secs(10)))
        .and_then(|r| r.into_value_for(stamp));
    assert!(actions.is_ok(), "codeAction request failed: {actions:?}");
}

fn assert_rename_format_and_diagnostics(
    session: &LspSession,
    client: &LspFeatureClient,
    doc: &LspDocumentSnapshot,
    temp: &TempCrate,
    disk_before: &str,
) {
    let stamp = doc.stamp();
    let call_pos = find_pos(GOOD_MAIN, "add(1, 2)", 1);
    let rename_edit = client
        .rename(doc, call_pos, "sum_values", CancellationToken::default())
        .and_then(|mut r| r.recv_timeout(Duration::from_secs(10)))
        .and_then(|r| r.into_value_for(stamp))
        .unwrap_or_else(|e| panic!("rename failed: {e:?}"));
    assert!(
        rename_edit.documents().iter().any(|d| d.edits().len() >= 2),
        "expected >= 2 rename edits, got {rename_edit:?}"
    );
    let disk_after = fs::read_to_string(&temp.main_rs).unwrap_or_default();
    assert_eq!(disk_before, disk_after, "rename preview must not mutate disk");
    let fmt_result = client
        .formatting(doc, 4, true, CancellationToken::default())
        .and_then(|mut r| r.recv_timeout(Duration::from_secs(10)))
        .and_then(|r| r.into_value_for(stamp));
    assert!(fmt_result.is_ok(), "formatting request failed: {fmt_result:?}");
    let broken_stamp = session.analysis_stamp(stamp.document_id, 2, 2, 1, 1);
    session
        .did_change(
            broken_stamp,
            DidChangeParams {
                uri: doc.uri().to_owned(),
                version: 2,
                text: BROKEN_MAIN.to_owned(),
            },
        )
        .unwrap_or_else(|e| panic!("didChange failed: {e:?}"));
    let diag_count = wait_for_diagnostics(
        session,
        broken_stamp,
        doc.uri(),
        2,
        BROKEN_MAIN,
        Instant::now() + Duration::from_secs(30),
    );
    assert!(diag_count >= 1, "expected >= 1 real rust-analyzer diagnostic");
}

#[test]
fn real_rust_analyzer_full_lsp_loop_and_clean_shutdown() {
    let Some(ra_path) = find_rust_analyzer() else {
        return;
    };
    let temp = TempCrate::create(GOOD_MAIN)
        .unwrap_or_else(|e| panic!("temp crate creation failed: {e}"));
    let root_uri = path_to_canonical_uri(&temp.root);
    let file_uri = path_to_canonical_uri(&temp.main_rs);
    let disk_before = fs::read_to_string(&temp.main_rs).unwrap_or_default();

    let transport = Arc::new(
        StdioTransport::spawn_in_dir(&ra_path, &[], Some(&temp.root))
            .unwrap_or_else(|e| panic!("spawn rust-analyzer failed: {e:?}")),
    );
    let dyn_transport: Arc<dyn LspTransport> = transport.clone();
    let session = Arc::new(
        LspSession::new(dyn_transport)
            .unwrap_or_else(|e| panic!("session creation failed: {e:?}")),
    );
    let _guard = SessionGuard {
        session: Arc::clone(&session),
        transport: Arc::clone(&transport),
    };
    let mut init_req = session
        .initialize_workspace(Some(&root_uri), Duration::from_secs(15), CancellationToken::default())
        .unwrap_or_else(|e| panic!("initialize request failed: {e:?}"));
    let init_resp = init_req
        .recv_timeout(Duration::from_secs(15))
        .unwrap_or_else(|e| panic!("initialize response failed: {e:?}"));
    let _encoding = session
        .accept_initialize_response(&init_resp.response)
        .unwrap_or_else(|e| panic!("accept initialize failed: {e:?}"));

    let doc_id = DocumentId::new(1);
    let stamp = session.analysis_stamp(doc_id, 1, 1, 1, 1);
    session
        .did_open(
            stamp,
            DidOpenParams {
                uri: file_uri.clone(),
                language_id: "rust".to_owned(),
                version: 1,
                text: GOOD_MAIN.to_owned(),
            },
        )
        .unwrap_or_else(|e| panic!("didOpen failed: {e:?}"));

    let client = LspFeatureClient::new(Arc::clone(&session), Duration::from_secs(15));
    let doc = LspDocumentSnapshot::from_parts(stamp, file_uri, GOOD_MAIN, []);
    let deadline = Instant::now() + Duration::from_secs(60);

    let symbols = wait_for_symbols(&client, &doc, deadline);
    assert!(symbols.iter().any(|s| s.name == "add"), "missing fn add in {symbols:?}");
    assert!(symbols.iter().any(|s| s.name == "main"), "missing fn main in {symbols:?}");
    assert_nav_completion_and_hints(&client, &doc, deadline);
    assert_sig_symbols_and_actions(&client, &doc, deadline);
    assert_rename_format_and_diagnostics(&session, &client, &doc, &temp, &disk_before);
    let _unused: &Path = &temp.root;
}

#[test]
fn real_rust_analyzer_code_action_offers_quick_fix_with_edit() {
    let Some(ra_path) = find_rust_analyzer() else {
        return;
    };
    let source = "fn main() {\n    let value = 1;\n    let _ = value + 2;\n}\n";
    let temp = TempCrate::create(source)
        .unwrap_or_else(|e| panic!("temp crate creation failed: {e}"));
    let root_uri = path_to_canonical_uri(&temp.root);
    let file_uri = path_to_canonical_uri(&temp.main_rs);
    let transport = Arc::new(
        StdioTransport::spawn_in_dir(&ra_path, &[], Some(&temp.root))
            .unwrap_or_else(|e| panic!("spawn rust-analyzer failed: {e:?}")),
    );
    let dyn_transport: Arc<dyn LspTransport> = transport.clone();
    let session = Arc::new(
        LspSession::new(dyn_transport).unwrap_or_else(|e| panic!("session failed: {e:?}")),
    );
    let _guard = SessionGuard {
        session: Arc::clone(&session),
        transport: Arc::clone(&transport),
    };
    let mut init_req = session
        .initialize_workspace(Some(&root_uri), Duration::from_secs(15), CancellationToken::default())
        .unwrap_or_else(|e| panic!("initialize failed: {e:?}"));
    let init_resp = init_req.recv_timeout(Duration::from_secs(15)).unwrap_or_else(|e| panic!("{e:?}"));
    let _ = session.accept_initialize_response(&init_resp.response).unwrap_or_else(|e| panic!("{e:?}"));
    let stamp = session.analysis_stamp(DocumentId::new(1), 1, 1, 1, 1);
    session
        .did_open(stamp, DidOpenParams { uri: file_uri.clone(), language_id: "rust".to_owned(), version: 1, text: source.to_owned() })
        .unwrap_or_else(|e| panic!("didOpen failed: {e:?}"));
    let client = LspFeatureClient::new(Arc::clone(&session), Duration::from_secs(15));
    let doc = LspDocumentSnapshot::from_parts(stamp, file_uri.clone(), source, []);
    let deadline = Instant::now() + Duration::from_secs(45);
    let _ = wait_for_symbols(&client, &doc, deadline);
    let target = find_pos(source, "value = 1", 0);
    let range = Utf8Range::new(target, target).unwrap_or_else(|e| panic!("{e:?}"));
    let mut applied_preview = None;
    let mut last_result = String::new();
    while Instant::now() < deadline {
        match client
            .code_actions(&doc, range.clone(), CancellationToken::default())
            .and_then(|mut req| req.recv_timeout(Duration::from_secs(5)))
            .and_then(|res| res.into_value_for(stamp))
        {
            Ok(actions) => {
                last_result = format!(
                    "Ok({} actions): {:?}",
                    actions.len(),
                    actions.iter().map(|a| (a.title(), a.edit().is_some())).collect::<Vec<_>>()
                );
                if let Some(edit) = actions
                    .iter()
                    .find_map(|a| a.edit().filter(|e| !e.documents().is_empty()))
                {
                    let updated = edit
                        .apply_to_document(&file_uri, source)
                        .unwrap_or_else(|e| panic!("apply_to_document failed: {e:?}"));
                    applied_preview = updated;
                    break;
                }
            }
            Err(err) => {
                last_result = format!("Err({err:?})");
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let updated = applied_preview.unwrap_or_else(|| {
        panic!("expected rust-analyzer codeAction with applicable WorkspaceEdit, last={last_result}")
    });
    assert_ne!(updated, source, "expected codeAction edit to modify source: {last_result}");
}
