// @author kongweiguang

#![cfg_attr(
    all(windows, not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]
#![deny(unsafe_code)]

//! Native Kode entry point with earliest PTY helper dispatch and clean product CLI modes.

use std::process::ExitCode;

mod cli;
mod crash;
mod explorer;
mod fixture;
pub(crate) mod font_bundle;
#[allow(
    dead_code,
    reason = "Single-source icon catalog with helper entries exercised by tests and renderers."
)]
pub(crate) mod icons;
#[allow(
    dead_code,
    unused_imports,
    reason = "Single-source IDEA Windows keymap table shared by commands, picker, and tests."
)]
pub(crate) mod keymap;
#[allow(
    dead_code,
    reason = "Domain I corrupt JSONC backup recovery and structured Logs ring buffer"
)]
mod ops_recovery;
pub mod plugin_host;
mod search_panel;
#[cfg(test)]
pub(crate) mod test_support;
#[allow(
    dead_code,
    unused_imports,
    reason = "Single-source metrics and 8-theme palette module shared by chrome and tests."
)]
pub(crate) mod theme;
mod workbench_app;

use cli::{CLI_USAGE, CliMode, parse_cli_args};
use fixture::bench::bench_cpu_4k_summary;
use fixture::{DEFAULT_VIEWPORT, WINDOW_TITLE, fixture_smoke_summary};
use kode_core::WorkbenchSettings;
use kpui::prelude::WindowConfig;
use workbench_app::{current_workspace_root, inspect_summary_json};

/// Validates startup settings before constructing any native window descriptor.
fn build_startup_window_config(settings: &WorkbenchSettings) -> Result<WindowConfig, String> {
    settings
        .validate()
        .map_err(|error| format!("Kode startup settings rejected: {error}"))?; // I18N-ALLOW: CLI stderr error before UI init
    WindowConfig::try_new(WINDOW_TITLE, DEFAULT_VIEWPORT)
        .map(|config| config.with_decorations(false))
        .map_err(|error| format!("Kode window descriptor rejected: {error}")) // I18N-ALLOW: CLI stderr error before UI init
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
        CliMode::Help => Ok(CLI_USAGE.to_owned()),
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
            targets,
            diff,
            wait,
            new_window,
            safe_mode,
            renderer,
            user_data_dir,
        } => launch_gui(
            &settings,
            descriptor,
            LaunchParams {
                targets,
                diff,
                wait,
                new_window,
                safe_mode,
                renderer,
                user_data_dir,
            },
        ),
    }
}

struct LaunchParams {
    targets: Vec<cli::PathTarget>,
    diff: Option<cli::DiffLaunchSpec>,
    wait: bool,
    new_window: bool,
    safe_mode: bool,
    renderer: Option<kpui::host::RenderBackendPreference>,
    user_data_dir: Option<std::path::PathBuf>,
}

fn launch_gui(
    settings: &WorkbenchSettings,
    descriptor: WindowConfig,
    params: LaunchParams,
) -> Result<String, String> {
    let isolation = if params.user_data_dir.is_some() {
        IsolationSource::CliFlag
    } else if env_var_is_non_empty("KODE_HOME") {
        IsolationSource::KodeHome
    } else {
        IsolationSource::None
    };
    let is_e2e = env_flag_is_enabled("KODE_E2E");
    let guard_reason = if cfg!(debug_assertions) {
        Some(GuardReason::DebugBuild)
    } else if is_e2e {
        Some(GuardReason::E2eEnv)
    } else if env_flag_is_enabled("CI") {
        Some(GuardReason::CiEnv)
    } else {
        None
    };
    ensure_isolated_user_data_dir(isolation, guard_reason)?;
    // Set explicit Windows AppUserModelID before creating any HWND for clean taskbar grouping.
    let _ = kpui::host::set_app_user_model_id("Kode.Editor");
    if let Some(dir) = params.user_data_dir {
        let _ = kode_core::workbench::set_user_data_dir_override(dir);
    }
    crash::install_panic_hook(kode_core::workbench::resolve_user_data_dir());
    if params.safe_mode {
        ops_recovery::set_safe_mode(true);
        ops_recovery::record_log(
            ops_recovery::LogLevel::Info,
            "safe-mode",
            "Safe mode enabled: skipping custom themes and plugins",
        );
    }
    if !params.new_window
        && let Some(profile_dir) = kode_core::workbench::resolve_user_data_dir()
    {
        let mode = if is_e2e {
            cli::InstanceMode::E2e
        } else {
            cli::InstanceMode::User
        };
        if cli::try_forward_to_existing_instance(
            &profile_dir,
            mode,
            &params.targets,
            params.diff.as_ref(),
            params.wait,
        )
        .unwrap_or(false)
        {
            return Ok("Forwarded to running Kode instance.".to_owned());
        }
    }
    let intent = workbench_app::controller::cli_launch::LaunchIntent {
        targets: params.targets,
        diff: params.diff,
        wait: params.wait,
    };
    let fallback = current_workspace_root()?;
    let profile_dir = kode_core::workbench::resolve_user_data_dir();
    let (root, _multi_root) =
        workbench_app::controller::cli_launch::resolve_launch_root_with_profile(
            &intent,
            profile_dir.as_deref(),
            &fallback,
        );
    fixture::run_native_workbench_with_launch(settings, descriptor, root, params.renderer, &intent)?;
    Ok("Kode closed cleanly.".to_owned())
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
            fixture::runtime_recovery::record_fatal(&error);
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
                targets: Vec::new(),
                diff: None,
                wait: false,
                new_window: false,
                safe_mode: false,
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
