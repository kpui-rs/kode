// @author kongweiguang
#![deny(unsafe_code)]

//! Native per-user and per-workspace settings path derivation.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use super::super::keymap::TargetOsProfile;

/// Returns the current user's native settings file using the process environment.
pub fn native_user_settings_path() -> io::Result<PathBuf> {
    native_user_settings_path_for(TargetOsProfile::current(), |key| std::env::var_os(key))
}

/// Returns the current platform's settings file using an injected environment lookup.
pub fn native_user_settings_path_with<F>(environment: F) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    native_user_settings_path_for(TargetOsProfile::current(), environment)
}

/// Resolves a settings file for an explicit OS profile and injected environment.
///
/// Keeping both inputs explicit makes Windows, macOS, and XDG behavior deterministic in
/// headless tests without mutating process-wide environment variables.
pub fn native_user_settings_path_for<F>(
    profile: TargetOsProfile,
    mut environment: F,
) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    match profile {
        TargetOsProfile::Windows => windows_path(&mut environment),
        TargetOsProfile::Macos => Ok(required_home(&mut environment)?
            .join("Library")
            .join("Application Support")
            .join("Kode")
            .join("settings.json")),
        TargetOsProfile::Linux => linux_path(&mut environment),
    }
}

/// Alias for callers that prefer an explicit OS-oriented function name.
pub fn native_user_settings_path_for_os<F>(
    profile: TargetOsProfile,
    environment: F,
) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    native_user_settings_path_for(profile, environment)
}

/// Alias for callers that inject both the OS profile and environment together.
pub fn native_user_settings_path_with_os<F>(
    profile: TargetOsProfile,
    environment: F,
) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    native_user_settings_path_for(profile, environment)
}

/// Returns the workspace-local settings file without accessing the filesystem.
#[must_use]
pub fn workspace_settings_path(root: impl AsRef<Path>) -> PathBuf {
    root.as_ref().join(".kode").join("settings.json")
}

/// Builds the Windows roaming path, retaining a home-directory fallback for stripped environments.
fn windows_path<F>(environment: &mut F) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    if let Some(app_data) = nonempty(environment("APPDATA")) {
        return Ok(PathBuf::from(app_data).join("Kode").join("settings.json"));
    }
    Ok(required_home(environment)?
        .join("AppData")
        .join("Roaming")
        .join("Kode")
        .join("settings.json"))
}

/// Builds the XDG path, falling back to the conventional home config directory.
fn linux_path<F>(environment: &mut F) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    if let Some(config_home) = nonempty(environment("XDG_CONFIG_HOME")) {
        return Ok(PathBuf::from(config_home)
            .join("kode")
            .join("settings.json"));
    }
    Ok(required_home(environment)?
        .join(".config")
        .join("kode")
        .join("settings.json"))
}

/// Converts an empty environment value into the same missing-value case as an unset variable.
fn nonempty(value: Option<OsString>) -> Option<OsString> {
    value.filter(|value| !value.is_empty())
}

/// Finds a home directory without reading the real environment during injected resolution.
fn required_home<F>(environment: &mut F) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    nonempty(environment("HOME"))
        .or_else(|| nonempty(environment("USERPROFILE")))
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "user home directory is unavailable",
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment<'a>(
        entries: &'a [(&'a str, &'a str)],
    ) -> impl FnMut(&str) -> Option<OsString> + 'a {
        move |key| {
            entries
                .iter()
                .find(|(candidate, _)| *candidate == key)
                .map(|(_, value)| OsString::from(value))
        }
    }

    #[test]
    fn windows_uses_app_data_and_workspace_uses_dot_kode() {
        let path = native_user_settings_path_for(
            TargetOsProfile::Windows,
            environment(&[("APPDATA", r"C:\Users\test\AppData\Roaming")]),
        )
        .unwrap_or_else(|error| panic!("Windows path failed: {error}"));
        assert_eq!(
            path,
            PathBuf::from(r"C:\Users\test\AppData\Roaming")
                .join("Kode")
                .join("settings.json")
        );
        assert_eq!(
            workspace_settings_path(Path::new("repo")),
            Path::new("repo").join(".kode").join("settings.json")
        );
    }

    #[test]
    fn macos_uses_application_support() {
        let path = native_user_settings_path_for(
            TargetOsProfile::Macos,
            environment(&[("HOME", "/Users/test")]),
        )
        .unwrap_or_else(|error| panic!("macOS path failed: {error}"));
        assert_eq!(
            path,
            PathBuf::from("/Users/test")
                .join("Library")
                .join("Application Support")
                .join("Kode")
                .join("settings.json")
        );
    }

    #[test]
    fn linux_prefers_xdg_and_falls_back_to_home() {
        let xdg = native_user_settings_path_for(
            TargetOsProfile::Linux,
            environment(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/home/test")]),
        )
        .unwrap_or_else(|error| panic!("XDG path failed: {error}"));
        assert_eq!(
            xdg,
            PathBuf::from("/xdg").join("kode").join("settings.json")
        );
        let fallback = native_user_settings_path_for(
            TargetOsProfile::Linux,
            environment(&[("HOME", "/home/test")]),
        )
        .unwrap_or_else(|error| panic!("fallback path failed: {error}"));
        assert_eq!(
            fallback,
            PathBuf::from("/home/test")
                .join(".config")
                .join("kode")
                .join("settings.json")
        );
    }

    #[test]
    fn missing_home_is_an_error_instead_of_a_relative_config_path() {
        let result = native_user_settings_path_for(TargetOsProfile::Linux, environment(&[]));
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }
}
