// @author kongweiguang
#![deny(unsafe_code)]

//! Remotes CRUD (`add`/`edit`/`rename`/`remove`/`fetch`) and Tags CRUD (lightweight/annotated/push/delete).

use std::collections::BTreeMap;

use crate::{GitCliRepo, GitError, redact_sensitive_text};

/// Configured Git remote with separate fetch and push URLs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteEntry {
    pub name: String,
    pub fetch_url: String,
    pub push_url: String,
}

/// Repository Git tag metadata (lightweight or annotated).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagEntry {
    pub name: String,
    pub target_oid: String,
    pub annotated: bool,
    pub message: Option<String>,
}

/// Lists all configured remotes with resolved fetch and push URLs.
pub fn list_remotes(repo: &GitCliRepo) -> Result<Vec<RemoteEntry>, GitError> {
    let out = run_git(repo, &["remote", "-v"], "remote-list")?;
    let mut map: BTreeMap<String, RemoteEntry> = BTreeMap::new();
    for line in out.lines() {
        let Some((name, rest)) = line.split_once('\t') else {
            continue;
        };
        let (url, kind) = rest.rsplit_once(' ').unwrap_or((rest, ""));
        let entry = map.entry(name.to_owned()).or_insert_with(|| RemoteEntry {
            name: name.to_owned(),
            fetch_url: String::new(),
            push_url: String::new(),
        });
        if kind.contains("fetch") {
            entry.fetch_url = url.to_owned();
        } else if kind.contains("push") {
            entry.push_url = url.to_owned();
        }
    }
    Ok(map.into_values().collect())
}

/// Adds a new named remote URL.
pub fn add_remote(repo: &GitCliRepo, name: &str, url: &str) -> Result<(), GitError> {
    let _ = run_git(repo, &["remote", "add", name, url], "remote-add")?;
    Ok(())
}

/// Updates a remote's fetch URL (and optionally push URL).
pub fn set_remote_url(
    repo: &GitCliRepo,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
) -> Result<(), GitError> {
    let _ = run_git(
        repo,
        &["remote", "set-url", name, fetch_url],
        "remote-set-url",
    )?;
    if let Some(push) = push_url {
        let _ = run_git(
            repo,
            &["remote", "set-url", "--push", name, push],
            "remote-set-push-url",
        )?;
    }
    Ok(())
}

/// Renames an existing remote cleanly.
pub fn rename_remote(repo: &GitCliRepo, old_name: &str, new_name: &str) -> Result<(), GitError> {
    let _ = run_git(
        repo,
        &["remote", "rename", old_name, new_name],
        "remote-rename",
    )?;
    Ok(())
}

/// Removes a configured remote.
pub fn remove_remote(repo: &GitCliRepo, name: &str) -> Result<(), GitError> {
    let _ = run_git(repo, &["remote", "remove", name], "remote-remove")?;
    Ok(())
}

/// Fetches from a specific remote (`git fetch <name> --prune`).
pub fn fetch_remote(repo: &GitCliRepo, name: &str) -> Result<String, GitError> {
    run_git(repo, &["fetch", name, "--prune"], "remote-fetch")
}

/// Lists all tags with target OID, annotation flag, and optional subject message.
pub fn list_tags(repo: &GitCliRepo) -> Result<Vec<TagEntry>, GitError> {
    let out = run_git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)\t%(objecttype)\t%(objectname)\t%(contents:subject)",
            "refs/tags",
        ],
        "tag-list",
    )?;
    let mut tags = Vec::new();
    for line in out.lines() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        let name = parts.next().unwrap_or("").to_owned();
        let kind = parts.next().unwrap_or("");
        let target_oid = parts.next().unwrap_or("").to_owned();
        let subject = parts.next().unwrap_or("");
        let annotated = kind == "tag";
        let message = if annotated && !subject.is_empty() {
            Some(subject.to_owned())
        } else {
            None
        };
        tags.push(TagEntry {
            name,
            target_oid,
            annotated,
            message,
        });
    }
    Ok(tags)
}

/// Creates a lightweight or annotated tag targeting `target` (e.g. `"HEAD"` or an OID).
pub fn create_tag(
    repo: &GitCliRepo,
    name: &str,
    target: &str,
    annotated_message: Option<&str>,
) -> Result<(), GitError> {
    let mut args = vec!["tag"];
    if let Some(msg) = annotated_message {
        args.extend(["-a", name, target, "-m", msg]);
    } else {
        args.extend([name, target]);
    }
    let _ = run_git(repo, &args, "tag-create")?;
    Ok(())
}

/// Pushes a single tag ref to `remote`.
pub fn push_tag(repo: &GitCliRepo, remote: &str, tag_name: &str) -> Result<(), GitError> {
    let refspec = format!("refs/tags/{tag_name}");
    let _ = run_git(repo, &["push", remote, &refspec], "tag-push")?;
    Ok(())
}

/// Checks out a tag (results in detached `HEAD`).
pub fn checkout_tag(repo: &GitCliRepo, tag_name: &str) -> Result<(), GitError> {
    let full = format!("refs/tags/{tag_name}");
    let _ = run_git(repo, &["checkout", &full], "tag-checkout")?;
    Ok(())
}

/// Deletes a local tag ref.
pub fn delete_local_tag(repo: &GitCliRepo, tag_name: &str) -> Result<(), GitError> {
    let _ = run_git(repo, &["tag", "-d", tag_name], "tag-delete-local")?;
    Ok(())
}

/// Deletes a remote tag explicitly via `git push <remote> --delete <tag>`.
pub fn delete_remote_tag(repo: &GitCliRepo, remote: &str, tag_name: &str) -> Result<(), GitError> {
    let _ = run_git(
        repo,
        &["push", remote, "--delete", tag_name],
        "tag-delete-remote",
    )?;
    Ok(())
}

fn run_git(repo: &GitCliRepo, args: &[&str], label: &'static str) -> Result<String, GitError> {
    let arguments = args
        .iter()
        .copied()
        .map(std::ffi::OsString::from)
        .collect::<Vec<_>>();
    let op_kind = crate::git::isolation::classify_git_operation(&arguments);
    let output = crate::git::isolation::GitCommandIsolation::build_command(
        op_kind, repo, false, &arguments,
    )?
    .output()
    .map_err(|err| GitError::GitUnavailable {
        message: err.to_string(),
    })?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: label,
            status: output.status.code(),
            stderr: redact_sensitive_text(String::from_utf8_lossy(&output.stderr).trim()),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
