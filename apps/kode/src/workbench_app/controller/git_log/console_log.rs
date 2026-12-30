// @author kongweiguang
#![deny(unsafe_code)]

//! Structured, bounded Git Console command recording and display formatting helpers.
//!
//! Reuses `kode_git::GitConsoleEntry` / `GitConsoleLog` as the single storage layer while
//! keeping command summaries concise, redacted, and capped to `CONSOLE_RING_CAP` entries.

use std::time::Instant;

use kode_git::redact_sensitive_text;

use super::GitLogController;

/// Bounded ring-buffer ceiling for the local console log and visible `Git -> Console` rows.
pub(crate) const CONSOLE_RING_CAP: usize = 200;
/// Maximum display length for a single commit message value inside a command summary.
const MAX_MESSAGE_ARG_CHARS: usize = 48;
/// Maximum display length for a complete command summary line.
const MAX_COMMAND_SUMMARY_CHARS: usize = 120;
/// Maximum display length for a trimmed stdout/stderr snippet shown on one console row.
const MAX_OUTPUT_SNIPPET_CHARS: usize = 140;

/// Formats Unix epoch milliseconds as `HH:MM:SS` (UTC) without pulling in a date crate.
#[must_use]
pub(crate) fn format_hhmmss(timestamp_ms: u64) -> String {
    let total_secs = timestamp_ms / 1_000;
    let day_secs = total_secs % 86_400;
    let hours = day_secs / 3_600;
    let minutes = (day_secs % 3_600) / 60;
    let seconds = day_secs % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// Builds a concise, secret-redacted `git ...` command summary from subprocess arguments.
#[must_use]
pub(crate) fn format_git_command_summary(args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push("git".to_owned());
    let mut redact_next_as_msg = false;
    for arg in args {
        if redact_next_as_msg {
            redact_next_as_msg = false;
            let single = collapse_whitespace(arg);
            let clipped = truncate_chars(&single, MAX_MESSAGE_ARG_CHARS);
            parts.push(format!("\"{clipped}\""));
            continue;
        }
        if arg == "-m" || arg == "--message" {
            parts.push(arg.clone());
            redact_next_as_msg = true;
            continue;
        }
        if let Some(inline_msg) = arg.strip_prefix("--message=") {
            let single = collapse_whitespace(inline_msg);
            let clipped = truncate_chars(&single, MAX_MESSAGE_ARG_CHARS);
            parts.push(format!("--message=\"{clipped}\""));
            continue;
        }
        if is_full_hex_oid(arg) {
            parts.push(arg.chars().take(7).collect());
            continue;
        }
        parts.push(arg.clone());
    }
    let joined = parts.join(" ");
    let redacted = redact_sensitive_text(&joined);
    truncate_chars(&redacted, MAX_COMMAND_SUMMARY_CHARS)
}

/// Extracts a concise single-line output snippet, preferring stderr over stdout.
#[must_use]
pub(crate) fn trim_console_snippet(stdout: &[u8], stderr_redacted: &str) -> String {
    if let Some(line) = first_non_empty_line(stderr_redacted) {
        return truncate_chars(&collapse_whitespace(line), MAX_OUTPUT_SNIPPET_CHARS);
    }
    let decoded = String::from_utf8_lossy(stdout);
    if let Some(line) = first_non_empty_line(&decoded) {
        let redacted = redact_sensitive_text(line);
        return truncate_chars(&collapse_whitespace(&redacted), MAX_OUTPUT_SNIPPET_CHARS);
    }
    String::new()
}

/// Formats a concise commit command summary for `Git -> Console`.
#[must_use]
pub(crate) fn format_commit_command_summary(message: &str, amend: bool) -> String {
    let subject = message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut args = vec!["commit".to_owned()];
    if amend {
        args.push("--amend".to_owned());
    }
    if !subject.is_empty() {
        args.push("-m".to_owned());
        args.push(subject.to_owned());
    }
    format_git_command_summary(&args)
}

fn first_non_empty_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_full_hex_oid(token: &str) -> bool {
    token.len() == 40 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.char_indices();
    if let Some((idx, _)) = iter.nth(max_chars) {
        let trimmed = text[..idx].trim_end();
        format!("{trimmed}\u{2026}")
    } else {
        text.to_owned()
    }
}

impl GitLogController {
    /// Records one structured Git command execution attributed to `repo_root` when supplied.
    pub(crate) fn record_git_console_in_repo(
        &mut self,
        repo_root: Option<&std::path::Path>,
        command_summary: &str,
        started: Instant,
        exit_code: Option<i32>,
        output: &str,
    ) {
        let summary = truncate_chars(
            &collapse_whitespace(&redact_sensitive_text(command_summary)),
            MAX_COMMAND_SUMMARY_CHARS,
        );
        let snippet = first_non_empty_line(output)
            .map(|line| truncate_chars(&collapse_whitespace(line), MAX_OUTPUT_SNIPPET_CHARS))
            .unwrap_or_default();
        let repo_name = repo_root
            .and_then(std::path::Path::file_name)
            .and_then(std::ffi::OsStr::to_str);
        self.record_console_in_repo(repo_name, &summary, started, exit_code, &snippet);
    }

    /// Records one structured Git command execution with elapsed duration into the shared console.
    pub(crate) fn record_git_console(
        &mut self,
        command_summary: &str,
        started: Instant,
        exit_code: Option<i32>,
        output: &str,
    ) {
        self.record_git_console_in_repo(None, command_summary, started, exit_code, output);
    }

    /// Records a completed Git mutation callback that did not retain its start `Instant`.
    pub(crate) fn record_git_console_now(
        &mut self,
        command_summary: &str,
        exit_code: Option<i32>,
        output: &str,
    ) {
        self.record_git_console(command_summary, Instant::now(), exit_code, output);
    }
}

#[cfg(test)]
#[path = "console_log_tests.rs"]
mod integration_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_hhmmss_handles_epoch_and_wraparound() {
        assert_eq!(format_hhmmss(0), "00:00:00");
        assert_eq!(format_hhmmss(3_661_000), "01:01:01");
        assert_eq!(format_hhmmss(86_399_999), "23:59:59");
        assert_eq!(format_hhmmss(86_405_000), "00:00:05");
    }

    #[test]
    fn command_summary_shortens_oids_messages_and_redacts_secrets() {
        let args = vec![
            "switch".to_owned(),
            "--detach".to_owned(),
            "0123456789abcdef0123456789abcdef01234567".to_owned(),
        ];
        assert_eq!(format_git_command_summary(&args), "git switch --detach 0123456");

        let commit = format_commit_command_summary("feat: ship console badges\n\nextra body", false);
        assert_eq!(commit, "git commit -m \"feat: ship console badges\"");

        let amend = format_commit_command_summary("fix: tweak copy", true);
        assert_eq!(amend, "git commit --amend -m \"fix: tweak copy\"");

        let long_msg = "a".repeat(80);
        let summary = format_commit_command_summary(&long_msg, false);
        assert!(summary.contains('\u{2026}'));
        assert!(summary.chars().count() <= MAX_COMMAND_SUMMARY_CHARS);
    }

    #[test]
    fn snippet_prefers_stderr_and_collapses_multiline_output() {
        assert_eq!(
            trim_console_snippet(b"stdout line\n", "\n  fatal: bad revision\n  hint: check\n"),
            "fatal: bad revision"
        );
        assert_eq!(
            trim_console_snippet(b"\n  [main abc1234] feat: demo\n 1 file changed\n", ""),
            "[main abc1234] feat: demo"
        );
        assert_eq!(trim_console_snippet(b"   \n", "  "), "");
    }

    #[test]
    fn local_console_ring_buffer_caps_at_200_and_clears() {
        let mut controller = GitLogController::new_lazy(std::path::PathBuf::from("."), None);
        for idx in 0..260_u32 {
            controller.record_git_console_now(&format!("git checkout branch-{idx}"), Some(0), "");
        }
        assert_eq!(controller.console.len(), CONSOLE_RING_CAP);
        let newest = controller.console.window_newest_first(0, 1);
        assert_eq!(newest[0].command_label, "git checkout branch-259");
        let oldest = controller.console.entries().front();
        assert_eq!(
            oldest.map(|e| e.command_label.as_str()),
            Some("git checkout branch-60")
        );
        controller.clear_console();
        assert!(controller.console.is_empty());
    }
}
