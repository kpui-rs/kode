// @author kongweiguang
#![deny(unsafe_code)]

//! Background discovery and startup for the active document's language server.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};

use kode_core::workbench::{JsonValue, JsoncParser, workspace_settings_path};
use kode_lsp::{DiscoverySource, LspServerConfig, builtin_server_configs, discover_lsp_servers};

use super::KodeWorkbench;
use crate::workbench_app::lsp::{LspIntegration, LspServerStatus};

/// Keeps at most one launch in flight and fences its result by workspace and language.
#[derive(Debug)]
pub(super) struct AutoLspState {
    enabled: bool,
    user_settings: String,
    attempted: Option<(PathBuf, String)>,
    pending: Option<PendingLaunch>,
    #[cfg(test)]
    test_enabled: bool,
}

/// Carries cancellation and identity alongside the receiver to fence rapid tab changes.
#[derive(Debug)]
struct PendingLaunch {
    receiver: Receiver<LaunchResult>,
    identity: (PathBuf, String),
    cancelled: Arc<AtomicBool>,
}

#[derive(Debug)]
struct LaunchResult {
    identity: (PathBuf, String),
    outcome: Result<Option<LspIntegration>, String>,
}

impl Default for AutoLspState {
    /// Enables language services by default while leaving test instances inert until requested.
    fn default() -> Self {
        Self {
            enabled: true,
            user_settings: String::new(),
            attempted: None,
            pending: None,
            #[cfg(test)]
            test_enabled: false,
        }
    }
}

impl Drop for AutoLspState {
    /// Stops a pending launch from publishing or starting after its workbench closes.
    fn drop(&mut self) {
        if let Some(pending) = &self.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
    }
}

impl KodeWorkbench {
    /// Carries persisted language settings into background discovery.
    pub(super) fn configure_lsp_auto_start(&mut self, enabled: bool, source: String) {
        if let Some(pending) = &self.lsp_auto.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
        self.lsp_auto.enabled = enabled;
        self.lsp_auto.user_settings = source;
        self.lsp_auto.attempted = None;
    }

    /// Applies the current enabled preference and permits a fresh attempt when re-enabled.
    pub(super) fn set_lsp_auto_enabled(&mut self, enabled: bool) {
        self.lsp_auto.enabled = enabled;
        self.lsp_auto.attempted = None;
        if !enabled && let Some(pending) = &self.lsp_auto.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
    }

    /// Retains user preferences when a workspace switch replaces the controller.
    pub(super) fn inherit_lsp_auto_preferences(&mut self, previous: &Self) {
        self.configure_lsp_auto_start(
            previous.lsp_auto.enabled,
            previous.lsp_auto.user_settings.clone(),
        );
        self.lsp.set_enabled(previous.lsp_auto.enabled);
    }

    /// Starts at most one worker, keeping filesystem discovery and the handshake off the UI thread.
    pub(super) fn request_lsp_auto_start(&mut self) {
        #[cfg(test)]
        if !self.lsp_auto.test_enabled {
            return;
        }
        if !self.lsp_auto.enabled || self.wake.is_none() {
            return;
        }
        let identity = self.lsp_identity();
        if let Some(pending) = &self.lsp_auto.pending {
            if identity.as_ref() != Some(&pending.identity) {
                pending.cancelled.store(true, Ordering::Release);
            }
            return;
        }
        let Some(identity) = identity else {
            return;
        };
        if self.lsp_auto.attempted.as_ref() == Some(&identity) {
            return;
        }
        let previous = if self.lsp.is_external_running() {
            let Ok(mut replacement) = LspIntegration::new() else {
                self.push_service_error("LSP fallback session could not start".to_owned());
                return;
            };
            if let Some(wake) = self.wake.clone() {
                replacement.set_wake_handle(wake);
            }
            Some(std::mem::replace(&mut self.lsp, replacement))
        } else {
            None
        };
        self.lsp_auto.attempted = Some(identity.clone());
        let source = self.lsp_auto.user_settings.clone();
        let wake = self.wake.clone();
        let (sender, receiver) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let worker_identity = identity.clone();
        let spawned = std::thread::Builder::new()
            .name("kode-lsp-start".to_owned())
            .spawn(move || {
                if let Some(mut previous) = previous {
                    previous.stop_external_server();
                }
                let outcome = launch_for_language(
                    &worker_identity.0,
                    &worker_identity.1,
                    &source,
                    &worker_cancelled,
                );
                let _ = sender.send(LaunchResult {
                    identity: worker_identity,
                    outcome,
                });
                if let Some(wake) = wake {
                    wake.notify();
                }
            });
        match spawned {
            Ok(_) => {
                self.lsp_auto.pending = Some(PendingLaunch {
                    receiver,
                    identity,
                    cancelled,
                });
            }
            Err(error) => self.push_service_error(format!("LSP worker could not start: {error}")),
        }
    }

    /// Publishes only a result for the still-active workspace and language, then synchronizes its tab.
    pub(super) fn poll_lsp_auto_start(&mut self) -> bool {
        let result = match self
            .lsp_auto
            .pending
            .as_ref()
            .map(|pending| pending.receiver.try_recv())
        {
            Some(Ok(result)) => result,
            Some(Err(TryRecvError::Empty)) | None => return false,
            Some(Err(TryRecvError::Disconnected)) => {
                self.lsp_auto.pending = None;
                self.push_service_error("LSP startup worker stopped unexpectedly".to_owned());
                return true;
            }
        };
        let cancelled = self
            .lsp_auto
            .pending
            .as_ref()
            .is_some_and(|pending| pending.cancelled.load(Ordering::Acquire));
        self.lsp_auto.pending = None;
        if cancelled {
            self.lsp_auto.attempted = None;
            self.request_lsp_auto_start();
            return false;
        }
        if !self.lsp_auto.enabled || self.lsp_identity().as_ref() != Some(&result.identity) {
            self.request_lsp_auto_start();
            return false;
        }
        match result.outcome {
            Ok(Some(mut integration)) => {
                if let Some(wake) = self.wake.clone() {
                    integration.set_wake_handle(wake);
                }
                self.lsp.stop_external_server();
                self.lsp = integration;
                self.sync_active_doc_to_lsp();
            }
            Ok(None) => return true,
            Err(error) => {
                self.lsp.status = LspServerStatus::Failed(error.clone());
                self.push_service_error(error);
            }
        }
        true
    }

    /// Derives a stable identity only for real file-backed documents with a known language.
    fn lsp_identity(&self) -> Option<(PathBuf, String)> {
        let path = self.active_tab()?.buffer().metadata().path()?;
        let language = kode_editor::Language::from_path(path.to_string_lossy().as_ref())
            .map(kode_editor::Language::id)?;
        Some((self.root.clone(), language.to_owned()))
    }
}

/// Resolves configured candidates first and starts a matching server using direct arguments.
fn launch_for_language(
    root: &Path,
    language: &str,
    user_source: &str,
    cancelled: &AtomicBool,
) -> Result<Option<LspIntegration>, String> {
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let workspace_file = workspace_settings_path(root);
    let workspace_source = std::fs::metadata(&workspace_file)
        .ok()
        .filter(|metadata| metadata.is_file() && metadata.len() <= 2 * 1024 * 1024)
        .and_then(|_| std::fs::read_to_string(&workspace_file).ok());
    let (mut configured, claimed_names) = workspace_source
        .as_deref()
        .and_then(|source| parse_server_settings(source, root))
        .or_else(|| parse_server_settings(user_source, root))
        .unwrap_or_default();
    let enabled_names: Vec<String> = configured
        .iter()
        .map(|server| server.server_name.clone())
        .collect();
    configured.extend(
        builtin_server_configs()
            .into_iter()
            .filter(|server| !claimed_names.contains(&server.server_name)),
    );
    let server = discover_lsp_servers(&configured)
        .into_iter()
        .find(|server| {
            (!claimed_names.contains(&server.server_name)
                || (server.source == DiscoverySource::ConfigOverride
                    && enabled_names.contains(&server.server_name)))
                && (server.languages.is_empty()
                    || server
                        .languages
                        .iter()
                        .any(|item| item.eq_ignore_ascii_case(language)))
        });
    let Some(server) = server else {
        return Ok(None);
    };
    if cancelled.load(Ordering::Acquire) {
        return Ok(None);
    }
    let mut integration = LspIntegration::new()?;
    integration.start_external_server_in_dir(
        &server.resolved_path.to_string_lossy(),
        &server.args,
        Some(root),
    )?;
    if cancelled.load(Ordering::Acquire) {
        integration.stop_external_server();
        return Ok(None);
    }
    integration.status = LspServerStatus::Running(server.server_name);
    Ok(Some(integration))
}

/// Parses bounded JSONC server entries without joining command arguments into a shell string.
fn parse_server_settings(source: &str, root: &Path) -> Option<(Vec<LspServerConfig>, Vec<String>)> {
    let document = JsoncParser.parse(source).ok()?;
    let servers = document
        .get("lsp.servers")
        .or_else(|| document.get("lsp")?.get("servers"))?
        .as_array()?;
    let mut out = Vec::new();
    let mut claimed = Vec::new();
    for entry in servers.iter().take(64) {
        let executable = entry
            .get("executable")
            .or_else(|| entry.get("command"))
            .and_then(JsonValue::as_str);
        let name = entry
            .get("name")
            .or_else(|| entry.get("id"))
            .and_then(JsonValue::as_str)
            .or(executable);
        let Some(name) = name.filter(|name| !name.trim().is_empty()) else {
            continue;
        };
        claimed.push(name.to_owned());
        if entry.get("autoStart").is_some_and(|value| value.as_bool() != Some(true)) {
            continue;
        }
        let Some(executable) = executable else {
            continue;
        };
        if executable.trim().is_empty() || executable.contains('\0') {
            continue;
        }
        let (Some(args), Some(languages)) = (
            string_array(entry.get("args")),
            string_array(entry.get("languages")),
        ) else {
            continue;
        };
        let path = Path::new(executable);
        let program = if !path.is_absolute() && executable.contains(['/', '\\']) {
            root.join(path).to_string_lossy().into_owned()
        } else {
            executable.to_owned()
        };
        out.push(
            LspServerConfig::new(name, program)
                .with_args(args)
                .with_languages(languages),
        );
    }
    Some((out, claimed))
}

/// Rejects malformed vectors and embedded NULs instead of silently changing arguments.
fn string_array(value: Option<&JsonValue>) -> Option<Vec<String>> {
    let Some(value) = value else {
        return Some(Vec::new());
    };
    let items = value.as_array()?;
    if items.len() > 128 {
        return None;
    }
    items
        .iter()
        .map(|item| {
            item.as_str()
                .filter(|text| !text.contains('\0'))
                .map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert!(matches!(result, Ok(None)), "unexpected fallback: {result:?}");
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
        let root =
            std::env::temp_dir().join(format!("kode-auto-lsp-{}-{nonce}", std::process::id()));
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
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            let _ = workbench.poll_async_services();
            if workbench.lsp_is_running()
                && std::fs::read_to_string(&marker).is_ok_and(|value| value.contains("didOpen"))
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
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
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while workbench.lsp_auto.pending.is_some() && std::time::Instant::now() < deadline {
            let _ = workbench.poll_async_services();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            workbench.lsp_auto.pending.is_none(),
            "cancelled launch did not finish"
        );
        assert!(!workbench.lsp_is_running());
        drop(workbench);
        let _ = std::fs::remove_dir_all(root);
    }
}
