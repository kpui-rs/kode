// @author kongweiguang
#![deny(unsafe_code)]

//! Validated workspace URIs with component-aware path normalization.

use core::fmt;

/// A normalized URI used as a stable workspace resource address.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkspaceUri {
    scheme: String,
    authority: String,
    path: String,
}

/// Failure while parsing or normalizing a workspace URI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceUriError {
    /// The URI scheme is missing or violates the ASCII scheme grammar.
    InvalidScheme,
    /// The hierarchical authority is malformed.
    InvalidAuthority,
    /// Query and fragment components are not part of workspace identity.
    UnsupportedSuffix,
    /// A percent escape is incomplete or contains a non-hex digit.
    InvalidPercentEscape,
    /// Path normalization would escape above an absolute URI root.
    PathEscapesRoot,
}

impl WorkspaceUri {
    /// Parses a hierarchical URI and normalizes dot segments without decoding separators.
    pub fn parse(input: &str) -> Result<Self, WorkspaceUriError> {
        let (scheme, remainder) = input
            .split_once(':')
            .ok_or(WorkspaceUriError::InvalidScheme)?;
        if !valid_scheme(scheme) {
            return Err(WorkspaceUriError::InvalidScheme);
        }
        if remainder.contains('?') || remainder.contains('#') {
            return Err(WorkspaceUriError::UnsupportedSuffix);
        }
        let hierarchical = remainder
            .strip_prefix("//")
            .ok_or(WorkspaceUriError::InvalidAuthority)?;
        let boundary = hierarchical.find('/').unwrap_or(hierarchical.len());
        let authority = &hierarchical[..boundary];
        let raw_path = &hierarchical[boundary..];
        if scheme.eq_ignore_ascii_case("file") && !authority.is_empty() {
            validate_authority(authority)?;
        } else if !scheme.eq_ignore_ascii_case("file") {
            if authority.is_empty() {
                return Err(WorkspaceUriError::InvalidAuthority);
            }
            validate_authority(authority)?;
        }
        validate_percent_escapes(authority)?;
        validate_percent_escapes(raw_path)?;
        validate_uri_characters(authority)?;
        validate_uri_characters(raw_path)?;
        let path = normalize_path(raw_path)?;
        Ok(Self {
            scheme: scheme.to_ascii_lowercase(),
            authority: authority.to_owned(),
            path,
        })
    }

    /// Returns the normalized lowercase scheme.
    #[must_use]
    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    /// Returns the authority without interpreting user or host separators.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// Returns the normalized URI path.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }
}

impl fmt::Display for WorkspaceUri {
    /// Formats the normalized URI with its original authority spelling.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}://{}{}",
            self.scheme, self.authority, self.path
        )
    }
}

/// Checks the RFC-style ASCII scheme prefix.
fn valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic())
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
}

/// Rejects whitespace and URI delimiters inside an authority component.
fn validate_authority(authority: &str) -> Result<(), WorkspaceUriError> {
    if authority
        .chars()
        .any(|character| character.is_ascii_whitespace() || matches!(character, '/' | '?' | '#'))
    {
        return Err(WorkspaceUriError::InvalidAuthority);
    }
    Ok(())
}

fn validate_uri_characters(component: &str) -> Result<(), WorkspaceUriError> {
    if component.chars().any(|character| {
        character.is_ascii_control() || character.is_ascii_whitespace() || character == '\\'
    }) {
        return Err(WorkspaceUriError::InvalidAuthority);
    }
    Ok(())
}

/// Verifies percent escapes while preserving encoded path separators as data.
fn validate_percent_escapes(component: &str) -> Result<(), WorkspaceUriError> {
    let bytes = component.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return Err(WorkspaceUriError::InvalidPercentEscape);
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    Ok(())
}

/// Collapses literal dot segments and refuses traversal above an absolute root.
fn normalize_path(path: &str) -> Result<String, WorkspaceUriError> {
    let absolute = path.starts_with('/');
    let mut segments = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if segments.last().is_some_and(|previous| *previous != "..") {
                    segments.pop();
                } else if absolute {
                    return Err(WorkspaceUriError::PathEscapesRoot);
                } else {
                    segments.push("..");
                }
            }
            value => segments.push(value),
        }
    }
    let joined = segments.join("/");
    if absolute {
        Ok(format!("/{joined}"))
    } else {
        Ok(joined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Confirms local, SSH, and WSL schemes normalize URI components safely.
    #[test]
    fn parses_local_and_remote_workspace_uris() {
        let local = WorkspaceUri::parse("FILE:///C:/repo/src/../lib");
        let ssh = WorkspaceUri::parse("ssh://user@Example.com/a/./b");
        let wsl = WorkspaceUri::parse("wsl://Ubuntu/home/kong/project");
        assert!(matches!(local, Ok(uri) if uri.to_string() == "file:///C:/repo/lib"));
        assert!(matches!(ssh, Ok(uri) if uri.path() == "/a/b"));
        assert!(matches!(wsl, Ok(uri) if uri.authority() == "Ubuntu"));
    }

    /// Confirms malformed escapes and root traversal are rejected.
    #[test]
    fn rejects_invalid_escapes_and_root_traversal() {
        assert_eq!(
            WorkspaceUri::parse("file:///../../secret"),
            Err(WorkspaceUriError::PathEscapesRoot)
        );
        assert_eq!(
            WorkspaceUri::parse("ssh://host/%2"),
            Err(WorkspaceUriError::InvalidPercentEscape)
        );
    }
}
