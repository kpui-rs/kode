// @author kongweiguang
#![deny(unsafe_code)]

//! Canonical Windows verbatim-prefix stripping and user-facing path formatting helpers.
//!
//! Internal filesystem operations and canonical `PathBuf` map keys keep native paths intact.
//! Route all clipboard payloads, recent-project displays, notices, and UI labels through these
//! helpers so raw `\\?\` / `//?/` extended-length prefixes never leak to users.

use std::borrow::Cow;
use std::path::Path;

/// Removes Windows extended-length verbatim prefixes (`\\?\`, `\\?\UNC\`, `//?/`, `//?/UNC/`).
///
/// Maps UNC verbatim paths to `\\server\share...` and strips leading verbatim prefixes from
/// local drive paths (`[A-Za-z]:...`), while leaving device paths (such as `\\?\Volume{...}`),
/// POSIX paths, and ordinary relative or absolute paths untouched without allocating.
#[must_use]
pub fn strip_verbatim_prefix(raw: &str) -> Cow<'_, str> {
    if let Some(rest) = strip_ascii_prefix_ci(raw, r"\\?\UNC\")
        .or_else(|| strip_ascii_prefix_ci(raw, "//?/UNC/"))
    {
        return Cow::Owned(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\").or_else(|| raw.strip_prefix("//?/"))
        && starts_with_windows_drive(rest)
    {
        return Cow::Borrowed(rest);
    }
    Cow::Borrowed(raw)
}

/// Formats a native [`Path`] for UI display or clipboard copy without Windows verbatim prefixes.
#[must_use]
pub fn format_display_path(path: &Path) -> String {
    strip_verbatim_prefix(&path.to_string_lossy()).into_owned()
}

/// Computes a `/`-separated path relative to `workspace_root` after stripping verbatim prefixes.
///
/// Handles mixed canonicalized (`\\?\C:\...`) and plain (`C:\...`) roots or targets, mixed slash
/// styles, and ASCII case-insensitive drive/root comparisons for Windows drive and UNC paths.
/// Returns `Some("")` when both paths name the same directory, or `None` when `path` lies outside
/// `workspace_root`.
#[must_use]
pub fn format_relative_display_path(workspace_root: &Path, path: &Path) -> Option<String> {
    let root = normalize_for_prefix_compare(workspace_root);
    let target = normalize_for_prefix_compare(path);
    if root.is_empty() {
        return None;
    }
    let case_insensitive = cfg!(windows) || (is_windows_style(&root) && is_windows_style(&target));
    if equals_with_case(&root, &target, case_insensitive) {
        return Some(String::new());
    }
    let root_base = root.trim_end_matches('/');
    let prefix = if root_base.is_empty() {
        "/".to_owned()
    } else {
        format!("{root_base}/")
    };
    if target.len() < prefix.len() || !target.is_char_boundary(prefix.len()) {
        return None;
    }
    if !equals_with_case(&target[..prefix.len()], &prefix, case_insensitive) {
        return None;
    }
    Some(target[prefix.len()..].to_owned())
}

/// Returns whether `raw` begins with a Windows drive designator (`C:`, `c:\`, `C:/`, etc.).
fn starts_with_windows_drive(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Returns whether a slash-normalized path uses Windows drive or UNC syntax.
fn is_windows_style(normalized: &str) -> bool {
    starts_with_windows_drive(normalized) || normalized.starts_with("//")
}

/// Normalizes verbatim prefix, separators, and trailing slashes for relative prefix matching.
fn normalize_for_prefix_compare(path: &Path) -> String {
    let lossy = path.to_string_lossy();
    let stripped = strip_verbatim_prefix(&lossy);
    let mut normalized = stripped.replace('\\', "/");
    while normalized.len() > 1 && normalized.ends_with('/') {
        let bytes = normalized.as_bytes();
        if bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            break;
        }
        normalized.pop();
    }
    normalized
}

/// Matches an ASCII prefix case-insensitively on a UTF-8 boundary.
fn strip_ascii_prefix_ci<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    let head = value.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| value.get(prefix.len()..))
        .flatten()
}

/// Compares two strings with optional ASCII case-folding.
fn equals_with_case(left: &str, right: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn strips_windows_drive_and_unc_verbatim_prefixes() {
        assert_eq!(strip_verbatim_prefix(r"\\?\C:\foo\bar.rs"), r"C:\foo\bar.rs");
        assert_eq!(strip_verbatim_prefix("//?/C:/foo/bar.rs"), "C:/foo/bar.rs");
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\srv\share\bar.rs"),
            r"\\srv\share\bar.rs"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\unc\srv\share\bar.rs"),
            r"\\srv\share\bar.rs"
        );
        assert_eq!(
            strip_verbatim_prefix("//?/UNC/nas/bin/clangd.exe"),
            r"\\nas/bin/clangd.exe"
        );
        assert_eq!(
            format_display_path(Path::new(r"\\?\C:\bin\gofmt.exe")),
            r"C:\bin\gofmt.exe"
        );
        assert_eq!(
            format_display_path(Path::new(r"\\?\UNC\srv\share\sub\file.rs")),
            r"\\srv\share\sub\file.rs"
        );
    }

    #[test]
    fn leaves_plain_posix_relative_and_device_paths_untouched() {
        for plain in [
            r"C:\plain\file.rs",
            r"\\srv\share\file.rs",
            "/usr/local/bin/rust-analyzer",
            "src/main.rs",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\dir\file.rs",
            r"\\?\PIPE\kode-ipc",
        ] {
            let result = strip_verbatim_prefix(plain);
            assert_eq!(result, plain);
            assert!(matches!(result, Cow::Borrowed(_)));
        }
    }

    #[test]
    fn computes_relative_paths_across_canonical_and_plain_roots() {
        assert_eq!(
            format_relative_display_path(
                Path::new(r"\\?\C:\repo"),
                Path::new(r"\\?\C:\repo\src\main.rs"),
            ),
            Some("src/main.rs".to_owned())
        );
        assert_eq!(
            format_relative_display_path(
                Path::new(r"\\?\C:\repo"),
                Path::new(r"C:\repo\src\main.rs"),
            ),
            Some("src/main.rs".to_owned())
        );
        assert_eq!(
            format_relative_display_path(
                Path::new(r"C:\repo"),
                Path::new(r"\\?\C:\repo\src\main.rs"),
            ),
            Some("src/main.rs".to_owned())
        );
        assert_eq!(
            format_relative_display_path(
                Path::new(r"\\?\C:\Repo\"),
                Path::new("c:/repo/src/sub/lib.rs"),
            ),
            Some("src/sub/lib.rs".to_owned())
        );
        assert_eq!(
            format_relative_display_path(
                Path::new(r"\\?\UNC\srv\share\repo"),
                Path::new(r"\\srv\share\repo\src\a.rs"),
            ),
            Some("src/a.rs".to_owned())
        );
        assert_eq!(
            format_relative_display_path(
                Path::new(r"\\?\C:\repo"),
                Path::new(r"C:\repo"),
            ),
            Some(String::new())
        );
        assert_eq!(
            format_relative_display_path(
                Path::new(r"\\?\C:\repo"),
                Path::new(r"C:\repo-other\src\a.rs"),
            ),
            None
        );
        assert_eq!(
            format_relative_display_path(
                Path::new(r"\\?\C:\repo"),
                Path::new(r"D:\other\a.rs"),
            ),
            None
        );
    }
}
