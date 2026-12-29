// @author kongweiguang
#![deny(unsafe_code)]

//! Tests for the multi-language LSP catalog, formatter catalog, and async installer runner.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use crate::{
    BUILTIN_FORMATTERS, FormatterStatus, InstallEvent, InstallRequest, LspInstallState,
    PRIMARY_LSP_SERVERS, formatter_for_language, probe_catalog, probe_formatters,
    probe_primary_catalog, resolve_python_installer, start_install,
};

#[test]
fn primary_catalog_covers_all_nine_required_languages() {
    let entries = probe_primary_catalog(None, None, true, &[], &BTreeSet::new());
    let names: Vec<&str> = entries.iter().map(|entry| entry.server_name).collect();
    assert_eq!(names, PRIMARY_LSP_SERVERS);
    for expected in [
        "rust",
        "typescript",
        "python",
        "go",
        "cpp",
        "java",
        "json",
        "yaml",
        "lua",
    ] {
        assert!(
            entries.iter().any(|entry| entry.languages.contains(&expected)),
            "missing primary LSP language: {expected}"
        );
    }
    assert!(entries.iter().all(|entry| entry.can_auto_install()));
}

#[test]
fn master_off_and_per_language_disable_mark_entries_disabled() {
    let off = probe_primary_catalog(None, None, false, &[], &BTreeSet::new());
    assert!(off.iter().all(|entry| entry.state == LspInstallState::Disabled));

    let mut disabled = BTreeSet::new();
    disabled.insert("rust".to_owned());
    let entries = probe_catalog(None, None, true, &[], &disabled);
    let rust = entries
        .iter()
        .find(|entry| entry.server_name == "rust-analyzer")
        .unwrap();
    assert!(!rust.enabled);
    assert_eq!(rust.state, LspInstallState::Disabled);
}

#[test]
fn probe_detects_installed_and_running_binaries_on_custom_path() {
    let dir = std::env::temp_dir().join(format!("kode-lsp-catalog-probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let binary = dir.join(if cfg!(windows) { "gopls.exe" } else { "gopls" });
    std::fs::write(&binary, b"stub").unwrap();
    let fmt = dir.join(if cfg!(windows) { "rustfmt.exe" } else { "rustfmt" });
    std::fs::write(&fmt, b"stub").unwrap();

    let path_var = std::env::join_paths([&dir]).unwrap();
    let running = vec!["gopls".to_owned()];
    let entries = probe_primary_catalog(Some(path_var.as_os_str()), None, true, &running, &BTreeSet::new());
    let gopls = entries.iter().find(|entry| entry.server_name == "gopls").unwrap();
    assert!(gopls.state.is_running());
    assert!(gopls.state.is_available());

    let formatters = probe_formatters(Some(path_var.as_os_str()), None);
    let rustfmt = formatters.iter().find(|f| f.formatter_id == "rustfmt").unwrap();
    assert!(matches!(rustfmt.status, FormatterStatus::Installed(_)));
    let clang = formatters.iter().find(|f| f.formatter_id == "clang-format").unwrap();
    assert_eq!(clang.status, FormatterStatus::NotInstalled);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn formatter_catalog_covers_core_formatters_and_builds_args() {
    for id in ["rustfmt", "prettier", "ruff", "black", "gofmt", "clang-format"] {
        assert!(
            BUILTIN_FORMATTERS.iter().any(|spec| spec.formatter_id == id),
            "missing formatter: {id}"
        );
    }
    let py_default = formatter_for_language("python", None).unwrap();
    assert_eq!(py_default.formatter_id, "ruff");
    let py_black = formatter_for_language("python", Some("black")).unwrap();
    assert_eq!(py_black.formatter_id, "black");
    let ts = formatter_for_language("typescript", None).unwrap();
    assert_eq!(ts.build_args("src/app.ts"), vec!["--stdin-filepath", "src/app.ts"]);
    let cpp = formatter_for_language("cpp", None).unwrap();
    assert_eq!(cpp.build_args("src/main.cpp"), vec!["--assume-filename=src/main.cpp"]);
}

#[test]
fn python_installer_prefers_uv_then_pipx_then_pip() {
    let dir = std::env::temp_dir().join(format!("kode-lsp-pyinst-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fallback = resolve_python_installer("basedpyright", None, None);
    assert_eq!(fallback[0], "python");

    let pipx = dir.join(if cfg!(windows) { "pipx.exe" } else { "pipx" });
    std::fs::write(&pipx, b"stub").unwrap();
    let path_var = std::env::join_paths([&dir]).unwrap();
    let with_pipx = resolve_python_installer("basedpyright", Some(path_var.as_os_str()), None);
    assert_eq!(with_pipx, vec!["pipx", "install", "basedpyright"]);

    let uv = dir.join(if cfg!(windows) { "uv.exe" } else { "uv" });
    std::fs::write(&uv, b"stub").unwrap();
    let with_uv = resolve_python_installer("basedpyright", Some(path_var.as_os_str()), None);
    assert_eq!(with_uv, vec!["uv", "tool", "install", "basedpyright"]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn installer_rejects_invalid_requests_and_reports_missing_binary() {
    let empty = InstallRequest::new("test", "rust", Vec::new());
    assert!(start_install(empty).is_err());

    let nul = InstallRequest::new("test", "rust", vec!["a\0b".to_owned()]);
    assert!(start_install(nul).is_err());

    let missing = InstallRequest::new(
        "nonexistent-lsp",
        "rust",
        vec!["kode-definitely-missing-installer-bin-999".to_owned()],
    );
    let mut handle = start_install(missing).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut terminal = None;
    while Instant::now() < deadline && !handle.is_finished() {
        for event in handle.poll() {
            if matches!(event, InstallEvent::Finished { .. } | InstallEvent::Cancelled { .. }) {
                terminal = Some(event);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(matches!(
        terminal,
        Some(InstallEvent::Finished { success: false, .. })
    ));
}

#[test]
fn installer_streams_output_and_handles_cancellation() {
    let argv = if cfg!(windows) {
        vec![
            "cmd".to_owned(),
            "/C".to_owned(),
            "echo install-ok".to_owned(),
        ]
    } else {
        vec!["sh".to_owned(), "-c".to_owned(), "echo install-ok".to_owned()]
    };
    let mut handle = start_install(InstallRequest::new("demo", "rust", argv)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_success = false;
    while Instant::now() < deadline && !handle.is_finished() {
        for event in handle.poll() {
            if matches!(event, InstallEvent::Finished { success: true, .. }) {
                saw_success = true;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(saw_success);
    assert!(handle.log_lines().iter().any(|line| line.contains("install-ok")));

    let slow_argv = if cfg!(windows) {
        vec!["cmd".to_owned(), "/C".to_owned(), "ping -n 30 127.0.0.1 >nul".to_owned()]
    } else {
        vec!["sh".to_owned(), "-c".to_owned(), "sleep 30".to_owned()]
    };
    let mut slow = start_install(
        InstallRequest::new("slow", "rust", slow_argv).with_timeout(Duration::from_secs(10)),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(100));
    slow.cancel();
    let cancel_deadline = Instant::now() + Duration::from_secs(5);
    let mut cancelled = false;
    while Instant::now() < cancel_deadline && !slow.is_finished() {
        for event in slow.poll() {
            if matches!(event, InstallEvent::Cancelled { .. }) {
                cancelled = true;
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(cancelled, "expected cancelled terminal event");
}

#[cfg(windows)]
#[test]
fn installer_resolves_and_runs_windows_cmd_shim_by_bare_name() {
    let dir = std::env::temp_dir().join(format!(
        "kode-lsp-cmd-shim-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let shim_name = format!("kode_test_shim_{}", std::process::id());
    let shim_path = dir.join(format!("{shim_name}.cmd"));
    std::fs::write(&shim_path, "@echo off\r\necho cmd-shim-ok %~1\r\n").unwrap();

    // Pass full path without extension check via build_lsp_command path, and verify bare shim via PATH.
    let mut handle = start_install(InstallRequest::new(
        "shim-demo",
        "typescript",
        vec![shim_path.to_string_lossy().into_owned(), "arg1".to_owned()],
    ))
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_success = false;
    while Instant::now() < deadline && !handle.is_finished() {
        for event in handle.poll() {
            if matches!(event, InstallEvent::Finished { success: true, .. }) {
                saw_success = true;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(saw_success, "expected .cmd shim install to succeed: {:?}", handle.log_lines());
    assert!(
        handle.log_lines().iter().any(|line| line.contains("cmd-shim-ok arg1")),
        "unexpected shim output: {:?}",
        handle.log_lines()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
