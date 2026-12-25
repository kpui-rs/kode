// @author kongweiguang
#![deny(unsafe_code)]

//! Repository configuration trust gate auditing `<common_dir>/config` for dangerous keys.

use std::ffi::OsString;
use std::fs;
use std::path::Path;

/// One potentially unsafe directive discovered inside a repository's shared Git config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustFinding {
    /// Canonical dotted key name (for example `core.fsmonitor`).
    pub key: String,
    /// Raw configured value (redacted before display if secret-bearing).
    pub value: String,
}

/// Effective trust decision governing Git command execution for one repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoTrustState {
    /// No dangerous directives found, or the user explicitly trusted this repository.
    Trusted,
    /// Dangerous directives detected; user decision is pending.
    Untrusted {
        /// All hazardous keys discovered in `<common_dir>/config`.
        findings: Vec<TrustFinding>,
    },
    /// User or policy isolated reads with safe `-c` overrides and blocked hook writes.
    SafeReadOnly {
        /// Hazardous keys isolated by safe-read-only overrides.
        findings: Vec<TrustFinding>,
    },
}

impl RepoTrustState {
    /// Returns whether safe read-only `-c` overrides must be injected on Git commands.
    #[must_use]
    pub const fn requires_safe_isolation(&self) -> bool {
        matches!(self, Self::Untrusted { .. } | Self::SafeReadOnly { .. })
    }

    /// Returns discovered hazardous configuration findings, if any.
    #[must_use]
    pub fn findings(&self) -> &[TrustFinding] {
        match self {
            Self::Trusted => &[],
            Self::Untrusted { findings } | Self::SafeReadOnly { findings } => findings,
        }
    }
}

/// Audits `<common_dir>/config` (never `<worktree_root>/.git/config`) for dangerous keys.
#[must_use]
pub fn audit_common_dir_config(common_dir: &Path) -> RepoTrustState {
    let config_path = common_dir.join("config");
    let Ok(contents) = fs::read_to_string(&config_path) else {
        return RepoTrustState::Trusted;
    };
    audit_config_str(&contents)
}

/// Parses a Git INI config string and reports hazardous executable keys.
#[must_use]
pub fn audit_config_str(contents: &str) -> RepoTrustState {
    let mut findings = Vec::new();
    let mut section = String::new();
    let mut subsection = String::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[')
            && let Some(header) = rest.strip_suffix(']')
        {
            let (sec, sub) = parse_section_header(header.trim());
            section = sec;
            subsection = sub;
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let val = raw_val.trim();
        if val.is_empty() {
            continue;
        }
        if is_dangerous_key(&section, &subsection, &key, val) {
            let full_key = if subsection.is_empty() {
                format!("{section}.{key}")
            } else {
                format!("{section}.{subsection}.{key}")
            };
            findings.push(TrustFinding {
                key: full_key,
                value: crate::redact::redact_text(val),
            });
        }
    }
    if findings.is_empty() {
        RepoTrustState::Trusted
    } else {
        RepoTrustState::Untrusted { findings }
    }
}

/// Builds `-c` overrides that neutralize hooks, fsmonitor, pagers, and external diff drivers.
#[must_use]
pub fn safe_readonly_git_args(empty_hooks_dir: &Path) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-c"),
        OsString::from("core.fsmonitor=false"),
        OsString::from("-c"),
        OsString::from("core.pager=cat"),
        OsString::from("-c"),
        OsString::from("diff.external="),
        OsString::from("-c"),
        OsString::from(format!("core.hooksPath={}", empty_hooks_dir.display())),
    ];
    args.shrink_to_fit();
    args
}

fn parse_section_header(header: &str) -> (String, String) {
    if let Some((sec, rest)) = header.split_once(' ') {
        let sub = rest.trim().trim_matches('"').to_owned();
        (sec.trim().to_ascii_lowercase(), sub)
    } else {
        (header.to_ascii_lowercase(), String::new())
    }
}

fn is_dangerous_key(section: &str, subsection: &str, key: &str, value: &str) -> bool {
    match section {
        "core" => match key {
            "hookspath" | "sshcommand" | "pager" | "editor" => true,
            "fsmonitor" => !matches!(value.to_ascii_lowercase().as_str(), "false" | "0" | "no"),
            _ => false,
        },
        "filter" => !subsection.is_empty() && matches!(key, "clean" | "smudge" | "process"),
        "diff" => !subsection.is_empty() && matches!(key, "textconv" | "command"),
        "credential" => key == "helper",
        "alias" => value.trim_start().starts_with('!'),
        _ => false,
    }
}
