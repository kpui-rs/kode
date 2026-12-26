// @author kongweiguang
#![deny(unsafe_code)]

//! Workspace `tasks.json` discovery, palette descriptors, and trust-gated streaming runner.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;

use super::task::{TaskError, WorkspaceTrust};
use super::tasks_json::{DeclaredTask, ProblemMatch, collect_problem_matches, parse_tasks_jsonc};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 134_217_728;

/// Palette entry descriptor registered for `>Tasks: Run Task`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskPaletteEntry {
    pub command_id: String,
    pub display_label: String,
    pub task_label: String,
    pub group: Option<String>,
}

/// Completed task output lines, exit status, and parsed compiler problem spans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRunReport {
    pub exit_code: Option<i32>,
    pub lines: Vec<String>,
    pub problems: Vec<ProblemMatch>,
}

/// Failure modes returned by the trust-gated streaming task runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskRunError {
    TrustRequired,
    InvalidCwd(String),
    SpawnFailed(String),
}

/// Discovers `.kode/tasks.json` (preferred) or `.vscode/tasks.json` under `workspace_root`.
#[must_use]
pub fn discover_tasks_file(workspace_root: &Path) -> Option<PathBuf> {
    let preferred = workspace_root.join(".kode").join("tasks.json");
    if preferred.is_file() {
        return Some(preferred);
    }
    let fallback = workspace_root.join(".vscode").join("tasks.json");
    fallback.is_file().then_some(fallback)
}

/// Loads and parses workspace tasks using BOM-safe JSONC decoding.
pub fn load_workspace_tasks(workspace_root: &Path) -> Result<Vec<DeclaredTask>, String> {
    let Some(path) = discover_tasks_file(workspace_root) else {
        return Ok(Vec::new());
    };
    let raw = fs::read_to_string(&path)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
    parse_tasks_jsonc(crate::decode_text_input(&raw))
}

/// Builds `>Tasks: Run Task` palette entries for all declared workspace tasks.
#[must_use]
pub fn task_palette_entries(tasks: &[DeclaredTask]) -> Vec<TaskPaletteEntry> {
    tasks
        .iter()
        .map(|task| {
            let slug = task
                .label
                .chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() {
                        ch.to_ascii_lowercase()
                    } else {
                        '-'
                    }
                })
                .collect::<String>();
            TaskPaletteEntry {
                command_id: format!("tasks.run.{slug}"),
                display_label: format!("Tasks: Run Task — {}", task.label),
                task_label: task.label.clone(),
                group: task.group.clone(),
            }
        })
        .collect()
}

/// Resolves a task's optional `cwd` strictly inside `workspace_root`.
pub fn resolve_task_cwd(
    workspace_root: &Path,
    declared_cwd: Option<&str>,
) -> Result<PathBuf, TaskRunError> {
    let Some(raw) = declared_cwd.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(workspace_root.to_path_buf());
    };
    let rel = Path::new(raw);
    if rel.is_absolute() {
        return Err(TaskRunError::InvalidCwd(format!(
            "absolute task cwd is disallowed: {raw}"
        )));
    }
    let mut resolved = workspace_root.to_path_buf();
    for component in rel.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => resolved.push(part),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(TaskRunError::InvalidCwd(format!(
                    "task cwd escapes workspace root: {raw}"
                )));
            }
        }
    }
    if resolved.exists()
        && let (Ok(canon_root), Ok(canon_cwd)) =
            (fs::canonicalize(workspace_root), fs::canonicalize(&resolved))
        && !canon_cwd.starts_with(&canon_root)
    {
        return Err(TaskRunError::InvalidCwd(format!(
            "task cwd symlink escapes workspace root: {raw}"
        )));
    }
    Ok(resolved)
}

/// Executes a trust-checked task shell-free, streaming every stdout/stderr line via `on_line`.
pub fn run_declared_task_streaming(
    task: &DeclaredTask,
    workspace_root: &Path,
    trust: WorkspaceTrust,
    mut on_line: impl FnMut(&str),
) -> Result<TaskRunReport, TaskRunError> {
    let descriptor = task.authorize_launch(trust).map_err(|err| match err {
        TaskError::WorkspaceTrustRequired => TaskRunError::TrustRequired,
        TaskError::ProviderFailed => TaskRunError::SpawnFailed("task provider failed".to_owned()),
    })?;
    let cwd = resolve_task_cwd(workspace_root, task.cwd.as_deref())?;
    let mut cmd = Command::new(&descriptor.executable);
    cmd.args(&descriptor.arguments)
        .current_dir(&cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|err| TaskRunError::SpawnFailed(format!("{err}")))?;
    let (tx, rx) = mpsc::channel::<String>();
    let stdout_handle = child.stdout.take().and_then(|out| {
        let sender = tx.clone();
        thread::Builder::new()
            .name("kode-task-stdout".to_owned())
            .spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if sender.send(line).is_err() {
                        break;
                    }
                }
            })
            .ok()
    });
    let stderr_handle = child.stderr.take().and_then(|err| {
        let sender = tx.clone();
        thread::Builder::new()
            .name("kode-task-stderr".to_owned())
            .spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    if sender.send(line).is_err() {
                        break;
                    }
                }
            })
            .ok()
    });
    drop(tx);
    let mut lines = Vec::new();
    for line in rx {
        on_line(&line);
        lines.push(line);
    }
    if let Some(handle) = stdout_handle {
        let _ = handle.join();
    }
    if let Some(handle) = stderr_handle {
        let _ = handle.join();
    }
    let exit_code = child.wait().ok().and_then(|status| status.code());
    let problems = collect_problem_matches(&lines);
    Ok(TaskRunReport {
        exit_code,
        lines,
        problems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tasks_json::ProblemSeverity;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_ws(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root = std::env::temp_dir().join(format!("kode-task-{tag}-{}-{nanos}", std::process::id()));
        let _ = fs::create_dir_all(&root);
        root
    }

    #[test]
    fn discovers_kode_over_vscode_and_builds_palette_entries() {
        let root = make_temp_ws("discover");
        let vscode_dir = root.join(".vscode");
        let kode_dir = root.join(".kode");
        fs::create_dir_all(&vscode_dir).unwrap_or_else(|e| panic!("{e}"));
        fs::write(
            vscode_dir.join("tasks.json"),
            r#"{ "tasks": [{ "label": "VS Code Check", "command": "rustc", "args": ["--version"] }] }"#,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let from_vscode = load_workspace_tasks(&root).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(from_vscode[0].label, "VS Code Check");

        fs::create_dir_all(&kode_dir).unwrap_or_else(|e| panic!("{e}"));
        fs::write(
            kode_dir.join("tasks.json"),
            "\u{feff}{ // override\n \"tasks\": [{ \"label\": \"Kode Build\", \"command\": \"rustc\", \"args\": [\"--version\"], \"group\": \"build\" }] }",
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let from_kode = load_workspace_tasks(&root).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(from_kode[0].label, "Kode Build");
        let entries = task_palette_entries(&from_kode);
        assert_eq!(entries[0].display_label, "Tasks: Run Task — Kode Build");
        assert_eq!(entries[0].command_id, "tasks.run.kode-build");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn blocks_untrusted_launch_and_cwd_traversal() {
        let root = make_temp_ws("guard");
        let task = DeclaredTask {
            label: "escape".to_owned(),
            command: "rustc".to_owned(),
            args: vec!["--version".to_owned()],
            cwd: Some("../outside".to_owned()),
            group: None,
        };
        assert_eq!(
            run_declared_task_streaming(&task, &root, WorkspaceTrust::Untrusted, |_| {}),
            Err(TaskRunError::TrustRequired)
        );
        assert!(matches!(
            run_declared_task_streaming(&task, &root, WorkspaceTrust::Trusted, |_| {}),
            Err(TaskRunError::InvalidCwd(_))
        ));
        let abs_task = DeclaredTask {
            cwd: Some(root.to_string_lossy().into_owned()),
            ..task
        };
        assert!(matches!(
            run_declared_task_streaming(&abs_task, &root, WorkspaceTrust::Trusted, |_| {}),
            Err(TaskRunError::InvalidCwd(_))
        ));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn streams_real_rustc_task_and_extracts_problem_matches() {
        let root = make_temp_ws("stream");
        let broken = root.join("broken.rs");
        fs::write(&broken, "pub fn answer() -> i32 {\n    \"wrong\"\n}\n")
            .unwrap_or_else(|e| panic!("{e}"));
        let task = DeclaredTask {
            label: "check".to_owned(),
            command: "rustc".to_owned(),
            args: vec![
                "--crate-type".to_owned(),
                "lib".to_owned(),
                "--error-format=short".to_owned(),
                "broken.rs".to_owned(),
            ],
            cwd: None,
            group: Some("build".to_owned()),
        };
        let mut streamed = Vec::new();
        let report = run_declared_task_streaming(&task, &root, WorkspaceTrust::Trusted, |line| {
            streamed.push(line.to_owned());
        })
        .unwrap_or_else(|e| panic!("task failed to spawn: {e:?}"));
        assert_ne!(report.exit_code, Some(0));
        assert!(!streamed.is_empty(), "expected streamed rustc output");
        assert!(
            report.problems.iter().any(|p| p.path.ends_with("broken.rs")
                && p.line == 2
                && p.severity == ProblemSeverity::Error),
            "expected parsed rustc problem match, got {:?}",
            report.problems
        );

        let multiline = vec![
            "warning: unused variable: `x`".to_owned(),
            "  --> src/lib.rs:14:9".to_owned(),
        ];
        let matched = collect_problem_matches(&multiline);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].severity, ProblemSeverity::Warning);
        assert_eq!(matched[0].message, "unused variable: `x`");
        assert_eq!((matched[0].line, matched[0].column), (14, 9));
        let _ = fs::remove_dir_all(&root);
    }
}
