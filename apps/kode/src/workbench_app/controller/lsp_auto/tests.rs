// @author kongweiguang
#![deny(unsafe_code)]

//! Auto-start regression tests kept out of the production module for size limits.

use super::*;
use std::path::Path;
use kode_core::workbench::workspace_settings_path;

#[test]
fn server_settings_preserve_argument_boundaries_and_workspace_relative_paths() {
    let root = Path::new("workspace");
    let source = r#"{ // Comments and trailing commas are accepted.
            "lsp.servers": [{"id":"custom", "executable":"./bin/lsp", "args":["--stdio", "a; b"], "languages":["rust"]},],
        }"#;
    let (servers, claimed) =
        parse_server_settings(source, root).unwrap_or_else(|| panic!("server settings failed"));
    assert_eq!(claimed, ["custom"]);
    assert_eq!(servers.len(), 1);
    assert_eq!(
        servers[0].executable,
        root.join("./bin/lsp").to_string_lossy()
    );
    assert_eq!(servers[0].args, ["--stdio", "a; b"]);
    assert_eq!(servers[0].languages, ["rust"]);
    assert!(parse_server_settings("{bad", root).is_none());
}

/// An explicitly disabled or invalid server must not fall back to a same-named PATH binary.
#[test]
fn disabled_and_invalid_servers_do_not_fall_back_to_path() {
    let root = std::env::temp_dir();
    for entry in [
        r#"{"name":"rust-analyzer","executable":"missing-kode-lsp","autoStart":false}"#,
        r#"{"name":"rust-analyzer","executable":"missing-kode-lsp","args":[3]}"#,
    ] {
        let source = format!(r#"{{"lsp.servers":[{entry}]}}"#);
        let result = launch_for_language(&root, "rust", &source, &AtomicBool::new(false));
        assert!(
            matches!(result, Ok(None)),
            "unexpected fallback: {result:?}"
        );
    }
}

/// Compiles a real executable fixture to exercise the shell-free process boundary.
fn compile_mock_server(root: &Path) -> PathBuf {
    let executable = root.join(if cfg!(windows) {
        "mock-lsp.exe"
    } else {
        "mock-lsp"
    });
    let mock_source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/workbench_app/controller/lsp_auto/mock_server.rs");
    let compiled = std::process::Command::new("rustc")
        .arg("--edition=2024")
        .arg(mock_source)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap_or_else(|error| panic!("rustc: {error}"));
    assert!(
        compiled.status.success(),
        "mock server compile failed: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    executable
}

/// Exercises the real background launch, JSON-RPC handshake, and document synchronization.
#[test]
fn configured_server_starts_without_prompt_and_receives_literal_arguments() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let root = std::env::temp_dir().join(format!("kode-auto-lsp-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(root.join("src")).unwrap_or_else(|error| panic!("mkdir: {error}"));
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n")
        .unwrap_or_else(|error| panic!("source: {error}"));
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='fixture'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap_or_else(|error| panic!("manifest: {error}"));
    let executable = compile_mock_server(&root);
    let marker = root.join("arguments.txt");
    let json_path = |path: &Path| {
        path.to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    };
    let source = format!(
        r#"{{"lsp.servers":[{{"name":"fixture","executable":"{}","args":["{}","literal; still-one-arg"],"languages":["rust"]}}]}}"#,
        json_path(&executable),
        json_path(&marker)
    );
    let mut workbench =
        KodeWorkbench::new(&root).unwrap_or_else(|error| panic!("workbench: {error}"));
    workbench.configure_lsp_auto_start(true, source);
    workbench.lsp_auto.test_enabled = true;
    workbench.set_wake_handle(crate::fixture::host::AsyncWakeHandle::default());
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let _ = workbench.poll_async_services();
        if workbench.lsp_is_running()
            && std::fs::read_to_string(&marker).is_ok_and(|value| value.contains("didOpen"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        workbench.lsp_is_running(),
        "server did not initialize: {:?}",
        workbench.lsp.server_status()
    );
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap_or_default(),
        "literal; still-one-arg\ndidOpen"
    );
    workbench.set_lsp_enabled(false);
    assert!(!workbench.lsp_is_running());
    workbench.set_lsp_enabled(true);
    assert!(workbench.lsp_auto.pending.is_some());
    workbench.set_lsp_enabled(false);
    let deadline = Instant::now() + Duration::from_secs(15);
    while workbench.lsp_auto.pending.is_some() && Instant::now() < deadline {
        let _ = workbench.poll_async_services();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(workbench.lsp_auto.pending.is_none(), "cancelled launch did not finish");
    assert!(!workbench.lsp_is_running());
    workbench.set_lsp_language_enabled("rust", false);
    assert!(workbench.disabled_lsp_languages().contains("rust"));
    workbench.set_lsp_language_enabled("rust", true);
    assert!(!workbench.disabled_lsp_languages().contains("rust"));
    workbench.restart_lsp_server("fixture");
    drop(workbench);
    let _ = std::fs::remove_dir_all(root);
}

/// Opening a Markdown file must never launch the Rust language server.
#[test]
fn markdown_does_not_start_rust_language_server() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let root =
        std::env::temp_dir().join(format!("kode-e5-markdown-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    let stub = root.join(if cfg!(windows) {
        "rust-lsp.exe"
    } else {
        "rust-lsp"
    });
    std::fs::write(&stub, b"stub").unwrap_or_else(|e| panic!("{e}"));
    let source = format!(
        r#"{{"lsp.servers":[{{"name":"rust-analyzer","executable":"{}","languages":["rust"]}}]}}"#,
        stub.to_string_lossy().replace('\\', "\\\\")
    );
    assert!(
        resolve_language_server(&root, "markdown", &source).is_none(),
        "Markdown must not resolve the Rust server"
    );
    let resolved = resolve_language_server(&root, "rust", &source)
        .unwrap_or_else(|| panic!("rust server should resolve"));
    assert_eq!(resolved.server_name, "rust-analyzer");
    assert_eq!(
        resolved.resolved_path,
        std::fs::canonicalize(&stub).unwrap_or_else(|e| panic!("{e}"))
    );
    let _ = std::fs::remove_dir_all(root);
}

/// User settings must win over project configuration and PATH discovery.
#[test]
fn user_settings_take_precedence_over_project_config() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let root =
        std::env::temp_dir().join(format!("kode-e5-precedence-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    let user_stub = root.join(if cfg!(windows) {
        "user-lsp.exe"
    } else {
        "user-lsp"
    });
    let project_stub = root.join(if cfg!(windows) {
        "project-lsp.exe"
    } else {
        "project-lsp"
    });
    std::fs::write(&user_stub, b"stub").unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&project_stub, b"stub").unwrap_or_else(|e| panic!("{e}"));
    let settings_path = workspace_settings_path(&root);
    if let Some(parent) = settings_path.parent() {
        std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("{e}"));
    }
    let project_source = format!(
        r#"{{"lsp.servers":[{{"name":"rust-analyzer","executable":"{}","languages":["rust"]}}]}}"#,
        project_stub.to_string_lossy().replace('\\', "\\\\")
    );
    std::fs::write(&settings_path, project_source).unwrap_or_else(|e| panic!("{e}"));
    let user_source = format!(
        r#"{{"lsp.servers":[{{"name":"rust-analyzer","executable":"{}","languages":["rust"]}}]}}"#,
        user_stub.to_string_lossy().replace('\\', "\\\\")
    );
    let resolved = resolve_language_server(&root, "rust", &user_source)
        .unwrap_or_else(|| panic!("server should resolve"));
    assert_eq!(
        resolved.resolved_path,
        std::fs::canonicalize(&user_stub).unwrap_or_else(|e| panic!("{e}"))
    );
    let _ = std::fs::remove_dir_all(root);
}

/// Enabling LSP (`false -> true`) must return immediately without synchronous PATH discovery or spawn.
#[test]
fn enabling_lsp_returns_immediately_without_blocking_ui_thread() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let root =
        std::env::temp_dir().join(format!("kode-w10-async-enable-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(root.join("src")).unwrap_or_else(|e| panic!("mkdir: {e}"));
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n")
        .unwrap_or_else(|e| panic!("source: {e}"));
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='fixture'\nversion='0.1.0'\nedition='2021'\n",
    )
    .unwrap_or_else(|e| panic!("manifest: {e}"));

    let mut workbench = KodeWorkbench::new(&root).unwrap_or_else(|e| panic!("wb: {e}"));
    workbench
        .open_file("src/main.rs")
        .unwrap_or_else(|e| panic!("open: {e}"));
    workbench.lsp_auto.test_enabled = true;
    workbench.set_wake_handle(crate::fixture::host::AsyncWakeHandle::default());
    assert!(!workbench.is_lsp_auto_enabled());

    let started = Instant::now();
    workbench.set_lsp_enabled(true);
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_millis(50),
        "set_lsp_enabled(true) blocked UI thread for {elapsed:?} (budget < 50ms)"
    );
    assert!(
        workbench.lsp_auto.pending.is_some(),
        "discovery and launch must be queued onto background worker"
    );

    workbench.set_lsp_enabled(false);
    let deadline = Instant::now() + Duration::from_secs(10);
    while workbench.lsp_auto.pending.is_some() && Instant::now() < deadline {
        let _ = workbench.poll_async_services();
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(workbench);
    let _ = std::fs::remove_dir_all(root);
}
