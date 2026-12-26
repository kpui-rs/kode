// @author kongweiguang
#![deny(unsafe_code)]

//! Fail-closed repository Git configuration auditing, including worktree and conditional includes.

mod gitdir;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::multi_repo::ResolvedGitDirs;

const MAX_INCLUDE_DEPTH: usize = 4;

/// Repository configuration state used to gate Git operations by their execution surface.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitRepoSafety {
    /// Every applicable repository configuration file parsed without restricted directives.
    Clean,
    /// Restricted repository directives were found and are available for operation-specific gates.
    Restricted(GitConfigAudit),
    /// A configuration file, include, condition, or syntax could not be audited safely.
    Unreadable,
}

/// Compatibility spelling for the repository configuration audit state.
pub type ConfigAudit = GitRepoSafety;

/// One repository-local directive that requires an operation-specific safety decision.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitConfigFinding {
    pub(crate) key: String,
    pub(crate) value: String,
    pub(crate) source: PathBuf,
}

impl GitConfigFinding {
    /// Returns the normalized dotted key name.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Returns the redacted configured value.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Returns the configuration file that supplied the directive.
    #[must_use]
    pub fn source(&self) -> &Path {
        &self.source
    }
}

/// Parsed restricted directives collected from repository and included configuration files.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitConfigAudit {
    pub(crate) findings: Vec<GitConfigFinding>,
}

impl GitConfigAudit {
    /// Returns all restricted repository directives in parse order.
    #[must_use]
    pub fn findings(&self) -> &[GitConfigFinding] {
        &self.findings
    }

    /// Returns whether a repository-local SSH command or credential helper was configured.
    #[must_use]
    pub fn blocks_remote_operations(&self) -> bool {
        self.findings.iter().any(|finding| {
            matches!(
                finding.key.as_str(),
                "core.sshcommand" | "credential.helper"
            )
        })
    }

    /// Returns whether a repository-local filter could execute while changing the worktree.
    #[must_use]
    pub fn blocks_worktree_mutations(&self) -> bool {
        self.findings
            .iter()
            .any(|finding| finding.key.starts_with("filter."))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuditFailure {
    Read,
    Syntax,
    IncludeDepth,
    IncludeCycle,
    IncludePath,
    UnsupportedCondition,
}

#[derive(Default)]
struct AuditState {
    findings: Vec<GitConfigFinding>,
    worktree_config: Option<bool>,
}

#[derive(Default)]
struct Section {
    name: String,
    subsection: String,
    include_matches: Option<bool>,
}

/// Audits shared and worktree-specific configuration, following supported include directives.
#[must_use]
pub fn audit_repo_config(dirs: &ResolvedGitDirs) -> GitRepoSafety {
    audit_git_config_dirs(&dirs.common_dir, &dirs.git_dir)
}

/// Audits `<common_dir>/config` and the applicable `<git_dir>/config.worktree` file.
#[must_use]
pub(crate) fn audit_git_config_dirs(common_dir: &Path, git_dir: &Path) -> GitRepoSafety {
    let mut state = AuditState::default();
    let mut active = HashSet::new();
    let common_config = common_dir.join("config");
    if audit_file(&common_config, git_dir, 0, &mut active, &mut state).is_err() {
        return GitRepoSafety::Unreadable;
    }

    let worktree_config = git_dir.join("config.worktree");
    let worktree_exists = match fs::symlink_metadata(&worktree_config) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return GitRepoSafety::Unreadable,
    };
    if (state.worktree_config == Some(true) || worktree_exists)
        && audit_file(&worktree_config, git_dir, 0, &mut active, &mut state).is_err()
    {
        return GitRepoSafety::Unreadable;
    }

    if state.findings.is_empty() {
        GitRepoSafety::Clean
    } else {
        GitRepoSafety::Restricted(GitConfigAudit {
            findings: state.findings,
        })
    }
}

#[must_use]
pub(crate) fn audit_common_config_only(common_dir: &Path) -> GitRepoSafety {
    let mut state = AuditState::default();
    let mut active = HashSet::new();
    if audit_file(
        &common_dir.join("config"),
        common_dir,
        0,
        &mut active,
        &mut state,
    )
    .is_err()
    {
        return GitRepoSafety::Unreadable;
    }
    if state.findings.is_empty() {
        GitRepoSafety::Clean
    } else {
        GitRepoSafety::Restricted(GitConfigAudit {
            findings: state.findings,
        })
    }
}

/// Parses a standalone config fragment for legacy callers that cannot provide repository paths.
#[must_use]
pub(crate) fn audit_config_text(contents: &str) -> GitRepoSafety {
    let mut state = AuditState::default();
    let mut active = HashSet::new();
    let source = Path::new("<inline-config>");
    if parse_contents(
        contents,
        source,
        Path::new("/"),
        0,
        &mut active,
        &mut state,
        false,
    )
    .is_err()
    {
        return GitRepoSafety::Unreadable;
    }
    if state.findings.is_empty() {
        GitRepoSafety::Clean
    } else {
        GitRepoSafety::Restricted(GitConfigAudit {
            findings: state.findings,
        })
    }
}

fn audit_file(
    path: &Path,
    git_dir: &Path,
    depth: usize,
    active: &mut HashSet<PathBuf>,
    state: &mut AuditState,
) -> Result<(), AuditFailure> {
    if depth > MAX_INCLUDE_DEPTH {
        return Err(AuditFailure::IncludeDepth);
    }
    let canonical = fs::canonicalize(path).map_err(|_| AuditFailure::Read)?;
    if !active.insert(canonical.clone()) {
        return Err(AuditFailure::IncludeCycle);
    }
    let contents = fs::read_to_string(&canonical).map_err(|_| AuditFailure::Read)?;
    let result = parse_contents(&contents, &canonical, git_dir, depth, active, state, true);
    active.remove(&canonical);
    result
}

fn parse_contents(
    contents: &str,
    source: &Path,
    git_dir: &Path,
    depth: usize,
    active: &mut HashSet<PathBuf>,
    state: &mut AuditState,
    follow_includes: bool,
) -> Result<(), AuditFailure> {
    let home = home_dir();
    let mut section = Section::default();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            section = parse_section(line)?;
            if section.name == "includeif" {
                let condition = gitdir::parse_condition(
                    &section.subsection,
                    home.as_deref().unwrap_or_else(|| Path::new("")),
                )
                .map_err(|_| AuditFailure::UnsupportedCondition)?;
                section.include_matches = Some(
                    gitdir::condition_matches(&condition, git_dir)
                        .map_err(|_| AuditFailure::UnsupportedCondition)?,
                );
            }
            continue;
        }

        let (key, value) = parse_entry(line)?;
        if section.name == "include" || section.name == "includeif" {
            if key != "path" {
                return Err(AuditFailure::Syntax);
            }
            if value.trim().is_empty() {
                return Err(AuditFailure::IncludePath);
            }
            let should_include = section.name == "include" || section.include_matches == Some(true);
            if should_include {
                if !follow_includes {
                    return Err(AuditFailure::IncludePath);
                }
                let include_path = resolve_include_path(source, &value, home.as_deref())?;
                audit_file(&include_path, git_dir, depth + 1, active, state)?;
            }
            continue;
        }

        if section.name == "extensions" && key == "worktreeconfig" {
            state.worktree_config = Some(parse_bool(&value).ok_or(AuditFailure::Syntax)?);
        }
        if is_restricted_key(&section, &key, &value) {
            let full_key = if section.subsection.is_empty() {
                format!("{}.{}", section.name, key)
            } else {
                format!("{}.{}.{}", section.name, section.subsection, key)
            };
            state.findings.push(GitConfigFinding {
                key: full_key,
                value: crate::redact::redact_text(value.trim()),
                source: source.to_path_buf(),
            });
        }
    }
    Ok(())
}

fn parse_section(line: &str) -> Result<Section, AuditFailure> {
    let Some(body) = line
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return Err(AuditFailure::Syntax);
    };
    let body = body.trim();
    let split = body.find(char::is_whitespace).unwrap_or(body.len());
    let name = &body[..split];
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(AuditFailure::Syntax);
    }
    let rest = body[split..].trim();
    let subsection = if rest.is_empty() {
        String::new()
    } else {
        parse_quoted(rest).ok_or(AuditFailure::Syntax)?
    };
    Ok(Section {
        name: name.to_ascii_lowercase(),
        subsection,
        include_matches: None,
    })
}

fn parse_entry(line: &str) -> Result<(String, String), AuditFailure> {
    let (raw_key, raw_value) = line
        .split_once('=')
        .map_or((line, "true"), |(key, value)| (key, value));
    let key = raw_key.trim();
    if key.is_empty()
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(AuditFailure::Syntax);
    }
    let value = parse_value(raw_value.trim())?;
    Ok((key.to_ascii_lowercase(), value))
}

fn parse_value(raw: &str) -> Result<String, AuditFailure> {
    if raw.starts_with('"') {
        let parsed = parse_quoted(raw).ok_or(AuditFailure::Syntax)?;
        return Ok(parsed);
    }
    let bytes = raw.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if (*byte == b'#' || *byte == b';') && index > 0 && bytes[index - 1].is_ascii_whitespace() {
            return Ok(raw[..index].trim_end().to_owned());
        }
        if *byte == 0 {
            return Err(AuditFailure::Syntax);
        }
    }
    Ok(raw.to_owned())
}

fn parse_quoted(raw: &str) -> Option<String> {
    let mut chars = raw.chars();
    if chars.next()? != '"' {
        return None;
    }
    let mut output = String::new();
    let mut escaped = false;
    let mut closed = false;
    let mut trailing = String::new();
    for character in chars {
        if closed {
            trailing.push(character);
            continue;
        }
        if escaped {
            output.push(match character {
                'n' => '\n',
                't' => '\t',
                'b' => '\u{0008}',
                '\\' => '\\',
                '"' => '"',
                _ => return None,
            });
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character == '"' {
            closed = true;
        } else if character == '\0' || (character.is_control() && character != '\t') {
            return None;
        } else {
            output.push(character);
        }
    }
    if escaped || !closed || !trailing.trim().is_empty() {
        return None;
    }
    Some(output)
}

fn resolve_include_path(
    source: &Path,
    raw: &str,
    home: Option<&Path>,
) -> Result<PathBuf, AuditFailure> {
    if raw.contains("%(prefix)") || raw.contains('\0') {
        return Err(AuditFailure::IncludePath);
    }
    let expanded = if raw == "~" {
        home.ok_or(AuditFailure::IncludePath)?.to_path_buf()
    } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        home.ok_or(AuditFailure::IncludePath)?
            .join(rest.replace('\\', "/"))
    } else if raw.starts_with('~') {
        return Err(AuditFailure::IncludePath);
    } else {
        PathBuf::from(raw)
    };
    if expanded.is_absolute() {
        Ok(expanded)
    } else {
        source
            .parent()
            .map(|parent| parent.join(expanded))
            .ok_or(AuditFailure::IncludePath)
    }
}

fn is_restricted_key(section: &Section, key: &str, value: &str) -> bool {
    match section.name.as_str() {
        "core" => match key {
            "hookspath" | "sshcommand" | "pager" | "editor" => true,
            "fsmonitor" => !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "false" | "0" | "no"
            ),
            _ => false,
        },
        "filter" => !section.subsection.is_empty(),
        "credential" => key == "helper",
        "diff" => {
            matches!(key, "external" | "command")
                || (!section.subsection.is_empty() && key == "textconv")
        }
        "alias" => value.trim_start().starts_with('!'),
        _ => false,
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::{GitRepoSafety, audit_config_text};

    #[test]
    fn standalone_audit_rejects_syntax_errors_and_detects_remote_keys() {
        assert_eq!(
            audit_config_text("[core\nsshCommand = custom"),
            GitRepoSafety::Unreadable
        );
        let safety = audit_config_text("[core]\nsshCommand = custom\n");
        let GitRepoSafety::Restricted(audit) = safety else {
            panic!("expected restricted config");
        };
        assert!(audit.blocks_remote_operations());
    }
}
