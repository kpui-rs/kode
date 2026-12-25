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

use fixture::{DEFAULT_VIEWPORT, WINDOW_TITLE, fixture_smoke_summary, run_native_workbench};
use kode_core::WorkbenchSettings;
use kpui::prelude::WindowConfig;
use workbench_app::{current_workspace_root, inspect_summary_json};

#[derive(Clone, Debug, PartialEq, Eq)]
enum CliMode {
    Launch(Option<PathBuf>),
    FixtureSmoke,
    CheckConfig,
    InspectSummary,
}

/// Validates startup settings before constructing any native window descriptor.
fn build_startup_window_config(settings: &WorkbenchSettings) -> Result<WindowConfig, String> {
    settings
        .validate()
        .map_err(|error| format!("Kode startup settings rejected: {error}"))?;
    WindowConfig::try_new(WINDOW_TITLE, DEFAULT_VIEWPORT)
        .map(|config| config.with_decorations(false))
        .map_err(|error| format!("Kode window descriptor rejected: {error}"))
}

/// Parses public application flags after the private PTY helper switch was handled in `main`.
fn parse_cli_args(args: &[String]) -> Result<CliMode, String> {
    match args {
        [] => Ok(CliMode::Launch(None)),
        [flag] if flag == "--fixture-smoke" => Ok(CliMode::FixtureSmoke),
        [flag] if flag == "--check-config" => Ok(CliMode::CheckConfig),
        [flag] if flag == "--inspect-summary" || flag == "--inspect" => {
            Ok(CliMode::InspectSummary)
        }
        [path] if !path.starts_with('-') => Ok(CliMode::Launch(Some(PathBuf::from(path)))),
        [unknown] => Err(format!(
            "unknown argument '{unknown}'. Usage: kode [path] [--fixture-smoke|--check-config|--inspect-summary]"
        )),
        _ => Err(
            "expected at most one option. Usage: kode [--fixture-smoke|--check-config|--inspect-summary]"
                .to_owned(),
        ),
    }
}

/// Runs one CLI mode and returns only its concise machine-readable result.
fn dispatch_cli(args: &[String]) -> Result<String, String> {
    let mode = parse_cli_args(args)?;
    let settings = WorkbenchSettings::new()
        .with_font_size_px(16.0)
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
        CliMode::Launch(path) => {
            let root = match path {
                Some(path) => path,
                None => current_workspace_root()?,
            };
            run_native_workbench(&settings, descriptor, root)?;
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
        assert_eq!(parse_cli_args(&[]), Ok(CliMode::Launch(None)));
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
            Ok(CliMode::Launch(Some(PathBuf::from("workspace"))))
        );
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
}
