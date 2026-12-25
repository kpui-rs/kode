// @author kongweiguang

#![cfg_attr(
    all(windows, not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]
#![deny(unsafe_code)]

//! Native Kode entry point with earliest PTY helper dispatch and clean product CLI modes.

use std::path::PathBuf;
use std::process::ExitCode;

mod explorer;
mod fixture;
#[allow(
    dead_code,
    reason = "WP-C1 single-source icon catalog consumed by Wave C migrations"
)]
pub(crate) mod icons;
#[allow(
    dead_code,
    unused_imports,
    reason = "WP-C1 single-source IDEA Windows keymap consumed by Wave C migrations"
)]
pub(crate) mod keymap;
pub mod plugin_host;
mod search_panel;
#[allow(
    dead_code,
    unused_imports,
    reason = "WP-C1 single-source metrics and 8-theme palette consumed by Wave C migrations"
)]
pub(crate) mod theme;
mod workbench_app;

use fixture::bench::bench_cpu_4k_summary;
use fixture::{
    DEFAULT_VIEWPORT, WINDOW_TITLE, fixture_smoke_summary, run_native_workbench_with_backend,
};
use kode_core::WorkbenchSettings;
use kpui::host::RenderBackendPreference;
use kpui::prelude::WindowConfig;
use workbench_app::{current_workspace_root, inspect_summary_json};

#[derive(Clone, Debug, PartialEq, Eq)]
enum CliMode {
    Launch {
        path: Option<PathBuf>,
        renderer: Option<RenderBackendPreference>,
        user_data_dir: Option<PathBuf>,
    },
    FixtureSmoke,
    CheckConfig,
    InspectSummary,
    BenchBackend,
}

/// Validates startup settings before constructing any native window descriptor.
fn build_startup_window_config(settings: &WorkbenchSettings) -> Result<WindowConfig, String> {
    settings
        .validate()
        .map_err(|error| format!("Kode startup settings rejected: {error}"))?; // I18N-ALLOW: CLI stderr error before UI init
    WindowConfig::try_new(WINDOW_TITLE, DEFAULT_VIEWPORT)
        .map(|config| config.with_decorations(false))
        .map_err(|error| format!("Kode window descriptor rejected: {error}")) // I18N-ALLOW: CLI stderr error before UI init
}

/// Parses `--renderer` value (`gpu`, `cpu`, `auto`).
fn parse_renderer_value(raw: &str) -> Result<RenderBackendPreference, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(RenderBackendPreference::Auto),
        "gpu" | "d3d11" => Ok(RenderBackendPreference::Gpu),
        "cpu" | "software" => Ok(RenderBackendPreference::Cpu),
        other => Err(format!(
            "unknown renderer '{other}'. Expected one of: auto, gpu, cpu" // I18N-ALLOW: CLI stderr flag usage error
        )),
    }
}

/// Parses public application flags after the private PTY helper switch was handled in `main`.
fn parse_cli_args(args: &[String]) -> Result<CliMode, String> {
    let usage = "Usage: kode [path] [--renderer auto|gpu|cpu] [--user-data-dir <path>] [--fixture-smoke|--check-config|--inspect-summary|--bench-backend]";
    let mut path: Option<PathBuf> = None;
    let mut renderer: Option<RenderBackendPreference> = None;
    let mut user_data_dir: Option<PathBuf> = None;
    let mut single_mode: Option<CliMode> = None;
    let mut idx = 0_usize;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if let Some(value) = arg.strip_prefix("--renderer=") {
            renderer = Some(parse_renderer_value(value)?);
            idx += 1;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--user-data-dir=") {
            if value.trim().is_empty() {
                return Err(format!("empty value for '--user-data-dir'. {usage}"));
            }
            user_data_dir = Some(PathBuf::from(value));
            idx += 1;
            continue;
        }
        match arg {
            "--renderer" => {
                let value = args
                    .get(idx + 1)
                    .ok_or_else(|| format!("missing value for '--renderer'. {usage}"))?;
                renderer = Some(parse_renderer_value(value)?);
                idx += 2;
            }
            "--user-data-dir" => {
                let value = args
                    .get(idx + 1)
                    .filter(|v| !v.trim().is_empty())
                    .ok_or_else(|| format!("missing value for '--user-data-dir'. {usage}"))?;
                user_data_dir = Some(PathBuf::from(value));
                idx += 2;
            }
            "--fixture-smoke" => {
                single_mode = Some(CliMode::FixtureSmoke);
                idx += 1;
            }
            "--check-config" => {
                single_mode = Some(CliMode::CheckConfig);
                idx += 1;
            }
            "--inspect-summary" | "--inspect" => {
                single_mode = Some(CliMode::InspectSummary);
                idx += 1;
            }
            "--bench-backend" => {
                single_mode = Some(CliMode::BenchBackend);
                idx += 1;
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown argument '{flag}'. {usage}"));
            }
            positional if path.is_none() => {
                path = Some(PathBuf::from(positional));
                idx += 1;
            }
            extra => {
                return Err(format!("unexpected extra argument '{extra}'. {usage}"));
            }
        }
    }
    if let Some(mode) = single_mode {
        if path.is_some() || renderer.is_some() || user_data_dir.is_some() {
            return Err(format!("expected at most one option. {usage}"));
        }
        return Ok(mode);
    }
    Ok(CliMode::Launch {
        path,
        renderer,
        user_data_dir,
    })
}

/// Checks whether an environment variable holds a non-empty value.
fn env_var_is_non_empty(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

/// Checks whether a boolean-style environment flag is enabled (`1`, `true`, etc.).
fn env_flag_is_enabled(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        let trimmed = value.trim();
        !trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IsolationSource {
    CliFlag,
    KodeHome,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GuardReason {
    DebugBuild,
    E2eEnv,
    CiEnv,
}

/// Refuses unisolated GUI launches in debug, E2E, or CI runs so real user data stays untouched.
fn ensure_isolated_user_data_dir(
    isolation: IsolationSource,
    guard_reason: Option<GuardReason>,
) -> Result<(), String> {
    if guard_reason.is_none() || isolation != IsolationSource::None {
        return Ok(());
    }
    let reason = match guard_reason {
        Some(GuardReason::DebugBuild) => "debug build",
        Some(GuardReason::E2eEnv) => "KODE_E2E",
        Some(GuardReason::CiEnv) => "CI",
        None => "guarded run",
    };
    Err(format!(
        "Refusing unisolated GUI launch ({reason}): pass --user-data-dir <temp-dir> or set \
         KODE_HOME so real user data stays untouched."
    ))
}

/// Runs one CLI mode and returns only its concise machine-readable result.
#[cold]
#[inline(never)]
fn dispatch_cli(args: &[String]) -> Result<String, String> {
    let mode = parse_cli_args(args)?;
    let settings = WorkbenchSettings::new()
        .with_font_size_px(theme::metrics::CODE_FONT)
        .with_tab_spaces(4);
    let descriptor = build_startup_window_config(&settings)?;
    match mode {
        CliMode::CheckConfig => Ok(format!(
            "{{\"mode\":\"check-config\",\"window\":\"{}\",\"size_px\":[{:.0},{:.0}],\"settings\":\"valid\"}}",
            descriptor.title(),
            descriptor.initial_size().width.0,
            descriptor.initial_size().height.0,
        )),
        CliMode::FixtureSmoke => {
            fixture_smoke_summary(&settings, &descriptor, current_workspace_root()?)
        }
        CliMode::InspectSummary => inspect_summary_json(current_workspace_root()?),
        CliMode::BenchBackend => {
            bench_cpu_4k_summary(&settings, &descriptor, current_workspace_root()?)
        }
        CliMode::Launch {
            path,
            renderer,
            user_data_dir,
        } => {
            let isolation = if user_data_dir.is_some() {
                IsolationSource::CliFlag
            } else if env_var_is_non_empty("KODE_HOME") {
                IsolationSource::KodeHome
            } else {
                IsolationSource::None
            };
            let guard_reason = if cfg!(debug_assertions) {
                Some(GuardReason::DebugBuild)
            } else if env_flag_is_enabled("KODE_E2E") {
                Some(GuardReason::E2eEnv)
            } else if env_flag_is_enabled("CI") {
                Some(GuardReason::CiEnv)
            } else {
                None
            };
            ensure_isolated_user_data_dir(isolation, guard_reason)?;
            if let Some(dir) = user_data_dir {
                let _ = kode_core::workbench::set_user_data_dir_override(dir);
            }
            let root = match path {
                Some(path) => path,
                None => current_workspace_root()?,
            };
            run_native_workbench_with_backend(&settings, descriptor, root, renderer)?;
            Ok("Kode closed cleanly.".to_owned())
        }
    }
}

/// Dispatches the private terminal helper before public flags, settings, or UI construction.
#[allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "application CLI bootstrap and explicit mode summaries"
)]
fn main() -> ExitCode {
    if let Some(helper_result) =
        kode_terminal::maybe_run_pty_helper_from_args(&std::env::args().collect::<Vec<_>>())
    {
        return match helper_result {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("Kode PTY helper failed: {error}");
                ExitCode::FAILURE
            }
        };
    }

    if std::env::args()
        .nth(1)
        .is_some_and(|argument| argument == "--kode-ext-reference-plugin")
    {
        return match plugin_host::run_reference_plugin_stdio() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Kode reference plugin failed: {error}");
                ExitCode::FAILURE
            }
        };
    }

    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match dispatch_cli(&args) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses the absence of user flags as the real native launch mode.
    #[test]
    fn cli_defaults_to_native_launch_mode() {
        assert_eq!(
            parse_cli_args(&[]),
            Ok(CliMode::Launch {
                path: None,
                renderer: None,
                user_data_dir: None,
            })
        );
    }

    /// Parses the bounded one-frame headless smoke mode.
    #[test]
    fn cli_parses_fixture_smoke_mode() {
        assert_eq!(
            parse_cli_args(&["--fixture-smoke".to_owned()]),
            Ok(CliMode::FixtureSmoke)
        );
    }

    /// Parses startup validation without creating a window.
    #[test]
    fn cli_parses_check_config_mode() {
        assert_eq!(
            parse_cli_args(&["--check-config".to_owned()]),
            Ok(CliMode::CheckConfig)
        );
    }

    /// Accepts both documented spellings for the redacted semantic inspection view.
    #[test]
    fn cli_parses_inspection_modes() {
        for flag in ["--inspect", "--inspect-summary"] {
            assert_eq!(
                parse_cli_args(&[flag.to_owned()]),
                Ok(CliMode::InspectSummary)
            );
        }
    }

    /// Rejects unsupported flags with a direct usage hint.
    #[test]
    fn cli_unknown_flag_returns_human_readable_usage() {
        let error = match parse_cli_args(&["--unknown".to_owned()]) {
            Ok(mode) => panic!("unknown flag unexpectedly parsed as {mode:?}"),
            Err(error) => error,
        };
        assert!(error.contains("unknown argument '--unknown'"));
        assert!(error.contains("Usage: kode"));
    }

    /// Parses one positional workspace path while still rejecting unknown long flags.
    #[test]
    fn cli_parses_positional_workspace_path_and_rejects_unknown_flags() {
        assert_eq!(
            parse_cli_args(&[String::from("workspace")]),
            Ok(CliMode::Launch {
                path: Some(PathBuf::from("workspace")),
                renderer: None,
                user_data_dir: None,
            })
        );
        assert_eq!(
            parse_cli_args(&[
                String::from("--renderer"),
                String::from("cpu"),
                String::from("--user-data-dir"),
                String::from("scratch/profile"),
                String::from("workspace"),
            ]),
            Ok(CliMode::Launch {
                path: Some(PathBuf::from("workspace")),
                renderer: Some(RenderBackendPreference::Cpu),
                user_data_dir: Some(PathBuf::from("scratch/profile")),
            })
        );
        assert_eq!(
            parse_cli_args(&[
                String::from("--renderer=gpu"),
                String::from("--user-data-dir=scratch/alt"),
            ]),
            Ok(CliMode::Launch {
                path: None,
                renderer: Some(RenderBackendPreference::Gpu),
                user_data_dir: Some(PathBuf::from("scratch/alt")),
            })
        );
        assert!(parse_cli_args(&[String::from("--user-data-dir=")]).is_err());
        assert!(parse_cli_args(&[String::from("--renderer=vulkan")]).is_err());
        let error = match parse_cli_args(&[String::from("--unknown")]) {
            Ok(mode) => panic!("unknown flag unexpectedly parsed as {mode:?}"),
            Err(error) => error,
        };
        assert!(error.contains("unknown argument '--unknown'"));
        assert!(error.contains("Usage: kode"));
    }

    /// Verifies startup window uses borderless chrome without a duplicate OS caption.
    #[test]
    fn startup_window_config_is_borderless() {
        let settings = WorkbenchSettings::new();
        let config = build_startup_window_config(&settings)
            .unwrap_or_else(|error| panic!("startup window config failed: {error}"));
        assert!(!config.decorations());
    }

    /// Checks that the single-binary PTY helper remains the earliest private dispatch.
    #[test]
    fn pty_helper_dispatch_precedes_reference_plugin_and_user_cli() {
        let source = include_str!("main.rs");
        let main_body = source
            .split_once("fn main() -> ExitCode {")
            .map(|(_, body)| body)
            .unwrap_or_else(|| panic!("main entry point source was not found"));
        let pty = main_body
            .find("maybe_run_pty_helper_from_args")
            .unwrap_or_else(|| panic!("early PTY helper dispatch was not found"));
        let reference = main_body
            .find("--kode-ext-reference-plugin")
            .unwrap_or_else(|| panic!("reference plugin dispatch was not found"));
        let cli = main_body
            .find("dispatch_cli(&args)")
            .unwrap_or_else(|| panic!("user CLI dispatch was not found"));
        assert!(pty < reference && reference < cli);
    }

    /// Refuses unisolated GUI launches in debug, E2E, or CI environments and allows explicit overrides.
    #[test]
    fn launch_guard_requires_isolation_in_debug_e2e_or_ci() {
        for reason in [
            GuardReason::DebugBuild,
            GuardReason::E2eEnv,
            GuardReason::CiEnv,
        ] {
            assert!(ensure_isolated_user_data_dir(IsolationSource::None, Some(reason)).is_err());
            assert!(ensure_isolated_user_data_dir(IsolationSource::CliFlag, Some(reason)).is_ok());
            assert!(ensure_isolated_user_data_dir(IsolationSource::KodeHome, Some(reason)).is_ok());
        }
        assert!(ensure_isolated_user_data_dir(IsolationSource::None, None).is_ok());
    }
}
