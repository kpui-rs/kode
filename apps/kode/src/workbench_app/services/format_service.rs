// @author kongweiguang
#![deny(unsafe_code)]

//! Non-blocking code formatter probe service and catalog-backed command resolution.

use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::Duration;

use kode_lsp::{
    BUILTIN_FORMATTERS, DynamicToolCatalog, FormatterCatalogEntry, InstallEvent, InstallHandle,
    InstallRequest, probe_formatters, resolve_python_installer, start_install,
};

use crate::fixture::host::AsyncWakeHandle;
use crate::workbench_app::shell_state::lsp_config::FormatterConfig;

/// Bounded capacity for async external format completion notifications.
const FORMAT_RESULT_CHANNEL_CAP: usize = 64;
/// Bounded capacity for formatter PATH probe results.
const FORMAT_PROBE_CHANNEL_CAP: usize = 64;

/// Input snapshot captured on the UI thread for one asynchronous external format run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExternalFormatRequest {
    pub(crate) doc_id: Option<u64>,
    pub(crate) base_rev: u64,
    pub(crate) source: String,
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) timeout: Duration,
}

/// Completed background external formatter execution guarded by `(doc_id, base_rev)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExternalFormatResult {
    pub(crate) job_id: u64,
    pub(crate) doc_id: Option<u64>,
    pub(crate) base_rev: u64,
    pub(crate) source: String,
    pub(crate) outcome: Result<String, String>,
}

#[derive(Debug)]
struct PendingFormatJob {
    job_id: u64,
    cancel: Arc<AtomicBool>,
}

/// Read-only state rendered by `pages_formatting::emit_formatting_page`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FormatServiceSnapshot {
    pub(crate) entries: Vec<FormatterCatalogEntry>,
    pub(crate) probing: bool,
    pub(crate) format_on_save: bool,
    pub(crate) installing_id: Option<String>,
    pub(crate) last_message: Option<String>,
}

/// Manages background formatter binary detection, one-click installation, and async formatting.
#[derive(Debug)]
pub(crate) struct FormatterProbeService {
    snapshot: FormatServiceSnapshot,
    pending_probe: Option<Receiver<Vec<FormatterCatalogEntry>>>,
    active_installer: Option<InstallHandle>,
    next_format_job_id: u64,
    pending_format: Option<PendingFormatJob>,
    format_tx: SyncSender<ExternalFormatResult>,
    format_rx: Receiver<ExternalFormatResult>,
    wake: Option<AsyncWakeHandle>,
}

impl Default for FormatterProbeService {
    /// Initializes an idle service with a private non-blocking external format completion channel.
    fn default() -> Self {
        let (format_tx, format_rx) = mpsc::sync_channel(FORMAT_RESULT_CHANNEL_CAP);
        Self {
            snapshot: FormatServiceSnapshot::default(),
            pending_probe: None,
            active_installer: None,
            next_format_job_id: 1,
            pending_format: None,
            format_tx,
            format_rx,
            wake: None,
        }
    }
}

impl Drop for FormatterProbeService {
    /// Signals any in-flight external formatter process to stop cleanly on teardown.
    fn drop(&mut self) {
        if let Some(pending) = &self.pending_format {
            pending.cancel.store(true, Ordering::Release);
        }
    }
}

impl FormatterProbeService {
    /// Creates an idle formatter service without spawning any process.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Attaches a UI wake handle signaled as soon as background formatter probing completes.
    pub(crate) fn set_wake_handle(&mut self, wake: AsyncWakeHandle) {
        self.wake = Some(wake);
    }

    /// Returns the latest non-blocking formatter snapshot.
    #[must_use]
    pub(crate) const fn snapshot(&self) -> &FormatServiceSnapshot {
        &self.snapshot
    }

    /// Synchronizes the `format_on_save` preference into the UI snapshot.
    pub(crate) const fn set_format_on_save(&mut self, enabled: bool) {
        self.snapshot.format_on_save = enabled;
    }

    /// Launches a background `PATH` probe for all built-in formatters.
    pub(crate) fn request_probe(&mut self) {
        if self.pending_probe.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(FORMAT_PROBE_CHANNEL_CAP);
        let wake = self.wake.clone();
        let spawned = thread::Builder::new()
            .name("kode-fmt-probe".to_owned())
            .spawn(move || {
                let path_var = env::var_os("PATH");
                let pathext_var = env::var_os("PATHEXT");
                let entries = probe_formatters(path_var.as_deref(), pathext_var.as_deref());
                let _ = tx.try_send(entries);
                if let Some(wake) = wake {
                    wake.notify();
                }
            });
        match spawned {
            Ok(_) => {
                self.pending_probe = Some(rx);
                self.snapshot.probing = true;
            }
            Err(error) => {
                self.snapshot.probing = false;
                self.snapshot.last_message = Some(format!("Formatter probe failed: {error}"));
            }
        }
    }

    /// Starts one cancellable background installation for a built-in formatter ID.
    pub(crate) fn start_formatter_install(&mut self, formatter_id: &str) -> Result<(), String> {
        if self
            .active_installer
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
        {
            return Err("another formatter installation is already running".to_owned());
        }
        let spec = BUILTIN_FORMATTERS
            .iter()
            .find(|spec| spec.formatter_id == formatter_id)
            .ok_or_else(|| format!("unknown formatter '{formatter_id}'"))?;
        if spec.install_argv.is_empty() {
            return Err(format!("bundled/manual formatter: {}", spec.install_hint));
        }
        let argv = if matches!(spec.formatter_id, "ruff" | "black") {
            let path_var = env::var_os("PATH");
            let pathext_var = env::var_os("PATHEXT");
            resolve_python_installer(spec.formatter_id, path_var.as_deref(), pathext_var.as_deref())
        } else {
            spec.install_argv.iter().map(|s| (*s).to_owned()).collect()
        };
        let request = InstallRequest::new(
            spec.formatter_id,
            spec.languages.first().copied().unwrap_or(""),
            argv,
        );
        let handle = start_install(request)?;
        self.snapshot.installing_id = Some(spec.formatter_id.to_owned());
        self.active_installer = Some(handle);
        Ok(())
    }

    /// Cancels an in-flight formatter installation, if any.
    pub(crate) fn cancel_install(&mut self) {
        if let Some(handle) = &self.active_installer {
            handle.cancel();
        }
    }

    /// Starts one non-blocking external formatter job off the UI thread, superseding any prior job.
    pub(crate) fn start_external_format(
        &mut self,
        request: ExternalFormatRequest,
    ) -> Result<u64, String> {
        if let Some(previous) = self.pending_format.take() {
            previous.cancel.store(true, Ordering::Release);
        }
        let job_id = self.next_format_job_id;
        self.next_format_job_id = job_id.wrapping_add(1).max(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let tx = self.format_tx.clone();
        let wake = self.wake.clone();
        thread::Builder::new()
            .name("kode-ext-format-async".to_owned())
            .spawn(move || {
                let outcome =
                    crate::workbench_app::messages::reduce_tools::format_save::execute_formatter_process(
                        &request.program,
                        &request.args,
                        request.cwd.as_deref(),
                        &request.source,
                        &worker_cancel,
                        request.timeout,
                    );
                let _ = tx.try_send(ExternalFormatResult {
                    job_id,
                    doc_id: request.doc_id,
                    base_rev: request.base_rev,
                    source: request.source,
                    outcome,
                });
                if let Some(wake) = wake {
                    wake.notify();
                }
            })
            .map_err(|err| format!("failed to spawn formatter worker: {err}"))?;
        self.pending_format = Some(PendingFormatJob { job_id, cancel });
        Ok(job_id)
    }

    /// Drains completed external format results, discarding any superseded job IDs.
    pub(crate) fn poll_format_result(&mut self) -> Option<ExternalFormatResult> {
        let mut latest = None;
        while let Ok(result) = self.format_rx.try_recv() {
            if self
                .pending_format
                .as_ref()
                .is_some_and(|pending| pending.job_id == result.job_id)
            {
                self.pending_format = None;
                latest = Some(result);
            }
        }
        latest
    }

    /// Returns whether an asynchronous external format job is still running.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_format_pending(&self) -> bool {
        self.pending_format.is_some()
    }

    /// Drains background probe and install events without blocking the UI thread.
    pub(crate) fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.pending_probe {
            match rx.try_recv() {
                Ok(entries) => {
                    self.pending_probe = None;
                    self.snapshot.probing = false;
                    self.snapshot.entries = entries;
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.pending_probe = None;
                    self.snapshot.probing = false;
                    changed = true;
                }
            }
        }
        if let Some(handle) = self.active_installer.as_mut() {
            let events = handle.poll();
            let mut re_probe = false;
            for event in events {
                changed = true;
                match event {
                    InstallEvent::Finished {
                        target,
                        success,
                        error,
                        ..
                    } => {
                        self.snapshot.installing_id = None;
                        self.snapshot.last_message = if success {
                            re_probe = true;
                            Some(format!("Installed {target}"))
                        } else {
                            error
                        };
                    }
                    InstallEvent::Cancelled { target } => {
                        self.snapshot.installing_id = None;
                        self.snapshot.last_message = Some(format!("Cancelled install for {target}"));
                        re_probe = true;
                    }
                    InstallEvent::Started { .. } | InstallEvent::Output { .. } => {}
                }
            }
            if handle.is_finished() {
                self.active_installer = None;
            }
            if re_probe {
                self.request_probe();
            }
        }
        changed
    }
}

/// Resolves the active formatter command for a file path from user config or built-in defaults.
#[cfg(test)]
#[must_use]
pub(crate) fn resolve_formatter_command(
    jsonc_source: &str,
    file_path: &str,
) -> Option<(String, Vec<String>)> {
    resolve_formatter_command_with_plugins(jsonc_source, file_path, None)
}

/// Resolves the active formatter command honoring user overrides, enabled plugins, and built-ins.
///
/// Falls back to the lowercase file extension when `kode_editor::Language::from_path` has no
/// built-in language entry so plugins can format custom languages cleanly.
#[must_use]
pub(crate) fn resolve_formatter_command_with_plugins(
    jsonc_source: &str,
    file_path: &str,
    dynamic_tools: Option<&DynamicToolCatalog>,
) -> Option<(String, Vec<String>)> {
    let ext_fallback = std::path::Path::new(file_path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase);
    let lang = kode_editor::Language::from_path(file_path)
        .map(|l| l.id().to_owned())
        .or(ext_fallback)?;
    let cfg = FormatterConfig::hydrate_from_jsonc(jsonc_source);
    if let Some(raw) = cfg.overrides.get(&lang) {
        let trimmed = raw.trim();
        let is_builtin = BUILTIN_FORMATTERS
            .iter()
            .any(|spec| spec.formatter_id.eq_ignore_ascii_case(trimmed));
        if !is_builtin
            && let Some(spec) =
                dynamic_tools.and_then(|cat| cat.formatter_for_language(&lang, Some(trimmed)))
            && spec.formatter_id.eq_ignore_ascii_case(trimmed)
        {
            return Some((spec.executable.clone(), spec.build_args(file_path)));
        }
        return cfg.resolve_command_for_path(&lang, file_path);
    }
    if let Some(spec) = dynamic_tools.and_then(|cat| cat.formatter_for_language(&lang, None)) {
        return Some((spec.executable.clone(), spec.build_args(file_path)));
    }
    cfg.resolve_command_for_path(&lang, file_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn formatter_probe_discovers_all_six_core_formatters() {
        let mut service = FormatterProbeService::new();
        service.request_probe();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && service.snapshot().probing {
            let _ = service.poll();
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!service.snapshot().probing);
        let ids: Vec<&str> = service
            .snapshot()
            .entries
            .iter()
            .map(|entry| entry.formatter_id)
            .collect();
        for expected in ["rustfmt", "prettier", "ruff", "black", "gofmt", "clang-format"] {
            assert!(ids.contains(&expected), "missing formatter {expected}");
        }
        assert!(service.start_formatter_install("unknown-fmt").is_err());
        service.cancel_install();
    }

    #[test]
    fn resolves_formatter_command_for_core_languages() {
        let (go_prog, _) = resolve_formatter_command("{}", "main.go").unwrap();
        assert_eq!(go_prog, "gofmt");
        let (py_prog, py_args) =
            resolve_formatter_command(r#"{"editor.formatters.python":"black"}"#, "app.py").unwrap();
        assert_eq!(py_prog, "black");
        assert_eq!(py_args, vec!["--quiet", "-"]);
    }

    #[test]
    fn plugin_contributed_formatter_resolves_live_and_clears_on_disable() {
        let mut catalog = DynamicToolCatalog::new();
        catalog.formatters.push(kode_lsp::DynamicFormatterSpec {
            plugin_id: "acme-suite".to_owned(),
            formatter_id: "acme-fmt".to_owned(),
            display_label: "Acme Format".to_owned(),
            languages: vec!["acme".to_owned(), "rust".to_owned()],
            executable: "acme-fmt".to_owned(),
            args: vec!["--stdin".to_owned()],
            stdin_mode: kode_lsp::DynamicFormatterSpec::parse_stdin_mode("assume_filename"),
        });

        let (prog, args) =
            resolve_formatter_command_with_plugins("{}", "demo.acme", Some(&catalog)).unwrap();
        assert_eq!(prog, "acme-fmt");
        assert_eq!(args, vec!["--stdin", "--assume-filename=demo.acme"]);

        // Explicit user override targeting a built-in takes precedence over the plugin formatter.
        let (rs_prog, _) = resolve_formatter_command_with_plugins(
            r#"{"editor.formatters.rust":"rustfmt"}"#,
            "lib.rs",
            Some(&catalog),
        )
        .unwrap();
        assert_eq!(rs_prog, "rustfmt");

        // Disabling clears the dynamic catalog so custom formatters stop resolving immediately.
        catalog.clear();
        assert!(resolve_formatter_command_with_plugins("{}", "demo.acme", Some(&catalog)).is_none());
    }

    #[test]
    fn format_result_channel_is_bounded_and_drop_cancels_pending_job() {
        let mut service = FormatterProbeService::new();
        for i in 0..FORMAT_RESULT_CHANNEL_CAP {
            let res = ExternalFormatResult {
                job_id: i as u64,
                doc_id: None,
                base_rev: 0,
                source: String::new(),
                outcome: Ok(String::new()),
            };
            assert!(service.format_tx.try_send(res).is_ok());
        }
        let overflow = ExternalFormatResult {
            job_id: 999,
            doc_id: None,
            base_rev: 0,
            source: String::new(),
            outcome: Ok(String::new()),
        };
        assert!(matches!(
            service.format_tx.try_send(overflow),
            Err(mpsc::TrySendError::Full(_))
        ));
        let cancel = Arc::new(AtomicBool::new(false));
        service.pending_format = Some(PendingFormatJob {
            job_id: 1,
            cancel: Arc::clone(&cancel),
        });
        drop(service);
        assert!(cancel.load(Ordering::Acquire));
    }
}
