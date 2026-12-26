// @author kongweiguang
#![deny(unsafe_code)]

//! JSONC `tasks.json` declaration parser, trust-gated runner descriptors, and problem matcher.

use super::task::{TaskDescriptor, TaskError, WorkspaceTrust};
use crate::workbench::jsonc::{JsonValue, JsoncParser};

/// Severity classified from one terminal task output line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemSeverity {
    Error,
    Warning,
    Info,
}

/// One clickable `file:line[:col]` diagnostic matched from task stdout/stderr.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProblemMatch {
    pub path: String,
    pub line: u64,
    pub column: u64,
    pub severity: ProblemSeverity,
    pub message: String,
}

/// Parsed task entry declared in `.kode/tasks.json` or `.vscode/tasks.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredTask {
    pub label: String,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub group: Option<String>,
}

impl DeclaredTask {
    /// Converts this declaration into a shell-free [`TaskDescriptor`].
    #[must_use]
    pub fn to_descriptor(&self) -> TaskDescriptor {
        TaskDescriptor {
            id: self.label.clone(),
            executable: self.command.clone(),
            arguments: self.args.clone(),
        }
    }

    /// Authorizes launch only after explicit Workspace Trust is granted.
    pub fn authorize_launch(&self, trust: WorkspaceTrust) -> Result<TaskDescriptor, TaskError> {
        let desc = self.to_descriptor();
        desc.authorize_launch(trust)?;
        Ok(desc)
    }
}

/// Parses a JSONC `tasks.json` document into validated [`DeclaredTask`] entries.
pub fn parse_tasks_jsonc(source: &str) -> Result<Vec<DeclaredTask>, String> {
    let root = JsoncParser
        .parse(source)
        .map_err(|err| format!("invalid tasks.json syntax: {err:?}"))?;
    let Some(items) = root
        .as_object()
        .and_then(|o| o.get("tasks"))
        .and_then(JsonValue::as_array)
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for raw in items {
        let Some(obj) = raw.as_object() else {
            continue;
        };
        let Some(command) = obj.get("command").and_then(JsonValue::as_str).map(str::trim) else {
            continue;
        };
        if command.is_empty() {
            continue;
        }
        let label = obj
            .get("label")
            .and_then(JsonValue::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(command)
            .to_owned();
        let args = obj
            .get("args")
            .and_then(JsonValue::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(JsonValue::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let cwd = obj.get("cwd").and_then(JsonValue::as_str).map(str::to_owned);
        let group = obj.get("group").and_then(JsonValue::as_str).map(str::to_owned);
        out.push(DeclaredTask {
            label,
            command: command.to_owned(),
            args,
            cwd,
            group,
        });
    }
    Ok(out)
}

/// Extracts a clickable `file:line[:col]` problem match from rustc, GCC/Clang, or MSVC/TS output.
#[must_use]
pub fn match_problem_line(raw_line: &str) -> Option<ProblemMatch> {
    let line = raw_line.trim();
    if let Some(rest) = line.strip_prefix("--> ") {
        let (path, ln, col) = split_colon_location(rest.trim())?;
        return Some(ProblemMatch {
            path,
            line: ln,
            column: col,
            severity: ProblemSeverity::Error,
            message: String::from("compiler location"),
        });
    }
    if let Some((loc, rest)) = line.split_once("): ")
        && let Some((path, coords)) = loc.rsplit_once('(')
        && let Some((ln_s, col_s)) = coords.split_once(',')
        && let (Ok(ln), Ok(col)) = (ln_s.trim().parse::<u64>(), col_s.trim().parse::<u64>())
    {
        return Some(ProblemMatch {
            path: path.trim().to_owned(),
            line: ln,
            column: col,
            severity: classify_severity(rest),
            message: rest.trim().to_owned(),
        });
    }
    let (head, msg) = line.split_once(": ")?;
    let (path, ln, col) = split_colon_location(head.trim())?;
    if path.is_empty() || path.contains(' ') {
        return None;
    }
    Some(ProblemMatch {
        path,
        line: ln,
        column: col,
        severity: classify_severity(msg),
        message: msg.trim().to_owned(),
    })
}

/// Scans task output lines and carries preceding `rustc` header severity/message onto `-->`.
#[must_use]
pub fn collect_problem_matches(lines: &[String]) -> Vec<ProblemMatch> {
    let mut matches = Vec::new();
    let mut pending_header: Option<(ProblemSeverity, String)> = None;
    for raw in lines {
        let trimmed = raw.trim();
        if let Some((sev, msg)) = parse_rustc_header(trimmed) {
            pending_header = Some((sev, msg));
            continue;
        }
        if let Some(mut hit) = match_problem_line(trimmed) {
            if trimmed.starts_with("--> ")
                && let Some((sev, msg)) = pending_header.take()
            {
                hit.severity = sev;
                hit.message = msg;
            } else {
                pending_header = None;
            }
            matches.push(hit);
        } else if trimmed.is_empty() {
            pending_header = None;
        }
    }
    matches
}

fn parse_rustc_header(trimmed: &str) -> Option<(ProblemSeverity, String)> {
    let (head, msg) = trimmed.split_once(": ")?;
    let is_error = head == "error" || (head.starts_with("error[") && head.ends_with(']'));
    let is_warning = head == "warning" || (head.starts_with("warning(") && head.ends_with(')'));
    let is_note = head == "note" || head == "help";
    let severity = if is_error {
        ProblemSeverity::Error
    } else if is_warning {
        ProblemSeverity::Warning
    } else if is_note {
        ProblemSeverity::Info
    } else {
        return None;
    };
    Some((severity, msg.trim().to_owned()))
}

fn split_colon_location(text: &str) -> Option<(String, u64, u64)> {
    let mut parts = text.rsplitn(3, ':');
    let last = parts.next()?.trim();
    let second = parts.next()?.trim();
    let third = parts.next();
    if let (Ok(ln), Ok(col), Some(path)) = (second.parse::<u64>(), last.parse::<u64>(), third) {
        return Some((path.trim().to_owned(), ln.max(1), col.max(1)));
    }
    if let Ok(ln) = last.parse::<u64>() {
        let path = match third {
            Some(prefix) => format!("{prefix}:{second}"),
            None => second.to_owned(),
        };
        return Some((path.trim().to_owned(), ln.max(1), 1));
    }
    None
}

fn classify_severity(text: &str) -> ProblemSeverity {
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("warning") || lower.contains(" warning") {
        ProblemSeverity::Warning
    } else if lower.starts_with("note") || lower.starts_with("info") {
        ProblemSeverity::Info
    } else {
        ProblemSeverity::Error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tasks_jsonc_and_enforces_workspace_trust() {
        let raw = r#"{
            // workspace build tasks
            "tasks": [
                { "label": "test", "command": "cargo", "args": ["test", "--quiet"], "group": "test" }
            ]
        }"#;
        let tasks = parse_tasks_jsonc(raw).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].label, "test");
        assert_eq!(tasks[0].args, vec!["test", "--quiet"]);
        assert_eq!(
            tasks[0].authorize_launch(WorkspaceTrust::Untrusted),
            Err(TaskError::WorkspaceTrustRequired)
        );
        assert!(tasks[0].authorize_launch(WorkspaceTrust::Trusted).is_ok());
    }

    #[test]
    fn matches_rustc_gcc_and_msvc_problem_lines() {
        let r = match_problem_line("  --> src/main.rs:12:5").unwrap_or_else(|| panic!("rustc"));
        assert_eq!((r.path.as_str(), r.line, r.column), ("src/main.rs", 12, 5));

        let g = match_problem_line("src/foo.c:8:3: warning: unused variable")
            .unwrap_or_else(|| panic!("gcc"));
        assert_eq!(g.severity, ProblemSeverity::Warning);
        assert_eq!((g.path.as_str(), g.line, g.column), ("src/foo.c", 8, 3));

        let m = match_problem_line("src/app.ts(22,9): error TS2304: Cannot find name")
            .unwrap_or_else(|| panic!("ts"));
        assert_eq!(m.severity, ProblemSeverity::Error);
        assert_eq!((m.path.as_str(), m.line, m.column), ("src/app.ts", 22, 9));
    }
}
