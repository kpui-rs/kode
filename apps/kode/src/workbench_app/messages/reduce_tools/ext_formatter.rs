// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded external CLI formatter process runner with timeout and process-tree cleanup.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MAX_FORMATTER_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

/// Resolves an optional configured external CLI formatter or safe language preset command.
#[cfg(test)]
#[must_use]
pub(crate) fn resolve_external_formatter(
    jsonc_source: &str,
    path: &str,
) -> Option<(String, Vec<String>)> {
    let lang = kode_editor::Language::from_path(path)?;
    let lang_id = lang.id();
    if let Ok(obj) = kode_core::workbench::JsoncParser.parse(jsonc_source) {
        let key = format!("editor.formatters.{lang_id}");
        if let Some(cmd) = obj.get(&key).and_then(|v| v.as_str()) {
            let parts: Vec<String> = cmd.split_whitespace().map(str::to_owned).collect();
            if let Some((prog, args)) = parts.split_first() {
                return Some((prog.clone(), args.to_vec()));
            }
        }
    }
    match lang {
        kode_editor::Language::Rust => {
            Some(("rustfmt".to_owned(), vec!["--edition".to_owned(), "2021".to_owned()]))
        }
        kode_editor::Language::Python => {
            Some(("ruff".to_owned(), vec!["format".to_owned(), "-".to_owned()]))
        }
        kode_editor::Language::C | kode_editor::Language::Cpp => {
            Some(("clang-format".to_owned(), vec![format!("--assume-filename={path}")]))
        }
        kode_editor::Language::JavaScript
        | kode_editor::Language::Jsx
        | kode_editor::Language::TypeScript
        | kode_editor::Language::Tsx
        | kode_editor::Language::Json => Some((
            "prettier".to_owned(),
            vec!["--stdin-filepath".to_owned(), path.to_owned()],
        )),
        _ => None,
    }
}

/// Runs an external CLI formatter in a background thread with timeout and process-tree cleanup.
pub(crate) fn run_external_formatter_bounded(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    input: &str,
    timeout: Duration,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    let program = program.to_owned();
    let args = args.to_vec();
    let cwd = cwd.map(Path::to_path_buf);
    let input = input.to_owned();
    let (tx, rx) = mpsc::channel();
    let worker_cancel = Arc::clone(&cancel);

    let _ = std::thread::Builder::new()
        .name("kode-ext-formatter".to_owned())
        .spawn(move || {
            let result = execute_formatter_process(
                &program,
                &args,
                cwd.as_deref(),
                &input,
                &worker_cancel,
                timeout,
            );
            let _ = tx.send(result);
        });

    match rx.recv_timeout(timeout) {
        Ok(res) => res,
        Err(_) => {
            cancel.store(true, Ordering::Release);
            Err(format!("formatter timed out after {} ms", timeout.as_millis()))
        }
    }
}

fn spawn_pipe_threads(
    child: &mut std::process::Child,
    input: &str,
) -> (
    Option<std::thread::JoinHandle<()>>,
    mpsc::Receiver<Vec<u8>>,
    mpsc::Receiver<String>,
) {
    let stdin_handle = child.stdin.take().and_then(|mut stdin| {
        let data = input.as_bytes().to_vec();
        std::thread::Builder::new()
            .name("kode-ext-fmt-stdin".to_owned())
            .spawn(move || {
                let _ = stdin.write_all(&data);
                drop(stdin);
            })
            .ok()
    });
    let (out_tx, out_rx) = mpsc::channel();
    if let Some(mut out) = child.stdout.take() {
        let _ = std::thread::Builder::new()
            .name("kode-ext-fmt-stdout".to_owned())
            .spawn(move || {
                use std::io::Read;
                let mut buf = Vec::new();
                let mut limited = out.by_ref().take((MAX_FORMATTER_OUTPUT_BYTES + 1) as u64);
                let _ = limited.read_to_end(&mut buf);
                let _ = out_tx.send(buf);
            });
    } else {
        let _ = out_tx.send(Vec::new());
    }
    let (err_tx, err_rx) = mpsc::channel();
    if let Some(mut err_pipe) = child.stderr.take() {
        let _ = std::thread::Builder::new()
            .name("kode-ext-fmt-stderr".to_owned())
            .spawn(move || {
                use std::io::Read;
                let mut buf = String::new();
                let mut limited = err_pipe.by_ref().take(64 * 1024);
                let _ = limited.read_to_string(&mut buf);
                let _ = err_tx.send(buf);
            });
    } else {
        let _ = err_tx.send(String::new());
    }
    (stdin_handle, out_rx, err_rx)
}

/// Executes an external formatter binary directly on the caller's worker thread with timeout.
pub(crate) fn execute_formatter_process(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    input: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<String, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("formatter cancelled".to_owned());
    }
    let resolved = kode_lsp::resolve_lsp_executable(program);
    let mut cmd = if let Some(ref resolved_path) = resolved {
        kode_lsp::build_lsp_command(resolved_path, args, cwd)
            .map_err(|err| format!("failed to prepare formatter '{program}': {err:?}"))?
    } else {
        let mut direct = Command::new(program);
        direct.args(args);
        if let Some(dir) = cwd {
            direct.current_dir(dir);
        }
        direct
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|err| format!("failed to launch formatter '{program}': {err}"))?;
    let pid = child.id();
    let (stdin_handle, out_rx, err_rx) = spawn_pipe_threads(&mut child, input);
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
            kill_process_tree(pid, &mut child);
            return Err(format!("formatter '{program}' cancelled or timed out"));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(handle) = stdin_handle {
                    let _ = handle.join();
                }
                let stdout = out_rx.recv_timeout(Duration::from_millis(200)).unwrap_or_default();
                if stdout.len() > MAX_FORMATTER_OUTPUT_BYTES {
                    return Err(format!("formatter '{program}' output exceeded limit"));
                }
                if !status.success() {
                    let stderr = err_rx.recv_timeout(Duration::from_millis(200)).unwrap_or_default();
                    let brief = stderr.lines().next().unwrap_or("non-zero exit");
                    return Err(format!("formatter '{program}' failed: {brief}"));
                }
                return String::from_utf8(stdout)
                    .map_err(|_| format!("formatter '{program}' produced invalid UTF-8"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(err) => {
                kill_process_tree(pid, &mut child);
                return Err(format!("formatter '{program}' wait error: {err}"));
            }
        }
    }
}

fn kill_process_tree(pid: u32, child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
    let _ = child.kill();
    let _ = child.wait();
}
