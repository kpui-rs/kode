// @author kongweiguang

#![deny(unsafe_code)]

//! Native Kode entry point with single-binary PTY helper dispatch and fixture CLI modes.

use std::process::ExitCode;

#[allow(
    dead_code,
    reason = "WP-27 composes the explorer controller into the shared workbench root"
)]
mod explorer;
mod fixture;
#[allow(
    dead_code,
    reason = "WP-27 composes the search panel controller into the shared workbench root"
)]
mod search_panel;

use fixture::{DEFAULT_VIEWPORT, WINDOW_TITLE, fixture_smoke_summary, run_native_workbench};
use kode_core::WorkbenchSettings;
use kpui::prelude::WindowConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CliMode {
    Launch,
    FixtureSmoke,
    CheckConfig,
}

/// Validates the app settings before creating the native window descriptor.
fn build_startup_window_config(settings: &WorkbenchSettings) -> Result<WindowConfig, String> {
    settings
        .validate()
        .map_err(|error| format!("Kode startup settings rejected: {error}"))?;
    WindowConfig::try_new(WINDOW_TITLE, DEFAULT_VIEWPORT)
        .map_err(|error| format!("Kode window descriptor rejected: {error}"))
}

/// Parses user-facing flags after the private PTY helper switch has already been handled.
fn parse_cli_args(args: &[String]) -> Result<CliMode, String> {
    match args {
        [] => Ok(CliMode::Launch),
        [flag] if flag == "--fixture-smoke" => Ok(CliMode::FixtureSmoke),
        [flag] if flag == "--check-config" => Ok(CliMode::CheckConfig),
        [unknown] => Err(format!(
            "unknown argument '{unknown}'. Usage: kode [--fixture-smoke|--check-config]"
        )),
        _ => Err(
            "expected at most one option. Usage: kode [--fixture-smoke|--check-config]".to_owned(),
        ),
    }
}

/// Runs one user mode and returns its concise success line for the CLI boundary to print.
fn dispatch_cli(args: &[String]) -> Result<String, String> {
    let mode = parse_cli_args(args)?;
    let settings = WorkbenchSettings::new()
        .with_font_size_px(14.0)
        .with_tab_spaces(4);
    let descriptor = build_startup_window_config(&settings)?;
    match mode {
        CliMode::CheckConfig => Ok(format!(
            "{{\"mode\":\"check-config\",\"window\":\"{}\",\"size_px\":[{},{}],\"settings\":\"valid\"}}",
            descriptor.title(),
            descriptor.initial_size().width.0,
            descriptor.initial_size().height.0,
        )),
        CliMode::FixtureSmoke => fixture_smoke_summary(&settings, &descriptor),
        CliMode::Launch => {
            run_native_workbench(&settings, descriptor)?;
            Ok("Kode closed cleanly.".to_owned())
        }
    }
}

/// Dispatches the PTY helper before settings, UI construction, or public CLI parsing.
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
        assert_eq!(parse_cli_args(&[]), Ok(CliMode::Launch));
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

    /// Checks the real main body invokes the helper before it can dispatch any UI CLI mode.
    #[test]
    fn pty_helper_dispatch_precedes_user_cli_dispatch() {
        let source = include_str!("main.rs");
        let main_body = source
            .split_once("fn main() -> ExitCode {")
            .map(|(_, body)| body)
            .unwrap_or_else(|| panic!("main entry point source was not found"));
        let helper_call = main_body
            .find("maybe_run_pty_helper_from_args")
            .unwrap_or_else(|| panic!("early PTY helper dispatch was not found"));
        let cli_dispatch = main_body
            .find("dispatch_cli(&args)")
            .unwrap_or_else(|| panic!("user CLI dispatch was not found"));
        assert!(helper_call < cli_dispatch);
    }
}
