// @author kongweiguang
#![deny(unsafe_code)]

//! Native per-user and per-workspace settings path derivation.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::super::keymap::TargetOsProfile;

static USER_DATA_DIR_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Canonical comment-preserving settings filename shared across `kode_core` and `apps/kode`.
pub const SETTINGS_FILE_NAME: &str = "settings.jsonc";
/// Legacy settings filename retained for backward-compatible read fallback.
pub const LEGACY_SETTINGS_FILE_NAME: &str = "settings.json";

/// Sets a process-wide user data directory override (used by `--user-data-dir <path>`).
///
/// Uses `OnceLock` instead of mutating process environment variables so startup stays safe
/// without `unsafe { std::env::set_var(...) }`.
pub fn set_user_data_dir_override(dir: PathBuf) -> Result<(), PathBuf> {
    USER_DATA_DIR_OVERRIDE.set(dir)
}

/// Returns the active process-wide `--user-data-dir` override when configured.
#[must_use]
pub fn user_data_dir_override() -> Option<&'static Path> {
    USER_DATA_DIR_OVERRIDE.get().map(PathBuf::as_path)
}

/// Resolves the live Kode user data directory (`--user-data-dir` -> `KODE_HOME` -> OS default).
#[must_use]
pub fn resolve_user_data_dir() -> Option<PathBuf> {
    resolve_user_data_dir_for(TargetOsProfile::current(), |key| std::env::var_os(key)).ok()
}

/// Resolves the Kode user data directory using an explicit OS profile and injected env lookup.
pub fn resolve_user_data_dir_for<F>(
    profile: TargetOsProfile,
    mut environment: F,
) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    if let Some(override_dir) = USER_DATA_DIR_OVERRIDE.get() {
        return Ok(override_dir.clone());
    }
    if let Some(kode_home) = nonempty(environment("KODE_HOME")) {
        return Ok(PathBuf::from(kode_home));
    }
    match profile {
        TargetOsProfile::Windows => {
            if let Some(app_data) = nonempty(environment("APPDATA")) {
                return Ok(PathBuf::from(app_data).join("kode"));
            }
            Ok(required_home(&mut environment)?
                .join("AppData")
                .join("Roaming")
                .join("kode"))
        }
        TargetOsProfile::Macos => Ok(required_home(&mut environment)?
            .join("Library")
            .join("Application Support")
            .join("kode")),
        TargetOsProfile::Linux => {
            if let Some(config_home) = nonempty(environment("XDG_CONFIG_HOME")) {
                return Ok(PathBuf::from(config_home).join("kode"));
            }
            Ok(required_home(&mut environment)?
                .join(".config")
                .join("kode"))
        }
    }
}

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
    if let Some(override_dir) = USER_DATA_DIR_OVERRIDE.get() {
        return Ok(override_dir.join(SETTINGS_FILE_NAME));
    }
    if let Some(kode_home) = nonempty(environment("KODE_HOME")) {
        return Ok(PathBuf::from(kode_home).join(SETTINGS_FILE_NAME));
    }
    match profile {
        TargetOsProfile::Windows => windows_path(&mut environment),
        TargetOsProfile::Macos => Ok(required_home(&mut environment)?
            .join("Library")
            .join("Application Support")
            .join("Kode")
            .join(SETTINGS_FILE_NAME)),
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
    root.as_ref().join(".kode").join(SETTINGS_FILE_NAME)
}

/// Returns the sibling legacy `settings.json` path when `canonical` targets `settings.jsonc`.
#[must_use]
pub fn legacy_settings_fallback_path(canonical: &Path) -> Option<PathBuf> {
    (canonical.file_name().and_then(|n| n.to_str()) == Some(SETTINGS_FILE_NAME))
        .then(|| canonical.with_file_name(LEGACY_SETTINGS_FILE_NAME))
}

/// Resolves the preferred readable settings path, falling back to legacy `settings.json`.
#[must_use]
pub fn existing_settings_path(canonical: &Path) -> PathBuf {
    if !canonical.exists()
        && let Some(legacy) = legacy_settings_fallback_path(canonical)
        && legacy.exists()
    {
        return legacy;
    }
    canonical.to_path_buf()
}

/// Builds the Windows roaming path, retaining a home-directory fallback for stripped environments.
fn windows_path<F>(environment: &mut F) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    if let Some(app_data) = nonempty(environment("APPDATA")) {
        return Ok(PathBuf::from(app_data).join("Kode").join(SETTINGS_FILE_NAME));
    }
    Ok(required_home(environment)?
        .join("AppData")
        .join("Roaming")
        .join("Kode")
        .join(SETTINGS_FILE_NAME))
}

/// Builds the XDG path, falling back to the conventional home config directory.
fn linux_path<F>(environment: &mut F) -> io::Result<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    if let Some(config_home) = nonempty(environment("XDG_CONFIG_HOME")) {
        return Ok(PathBuf::from(config_home)
            .join("kode")
            .join(SETTINGS_FILE_NAME));
    }
    Ok(required_home(environment)?
        .join(".config")
        .join("kode")
        .join(SETTINGS_FILE_NAME))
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
                .join("settings.jsonc")
        );
        assert_eq!(
            workspace_settings_path(Path::new("repo")),
            Path::new("repo").join(".kode").join("settings.jsonc")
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
                .join("settings.jsonc")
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
            PathBuf::from("/xdg").join("kode").join("settings.jsonc")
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
                .join("settings.jsonc")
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

    #[test]
    fn kode_home_overrides_platform_default_user_data_dir() {
        let dir = resolve_user_data_dir_for(
            TargetOsProfile::Windows,
            environment(&[
                ("KODE_HOME", r"C:\scratch\kode-home"),
                ("APPDATA", r"C:\Users\real\AppData\Roaming"),
            ]),
        )
        .unwrap_or_else(|error| panic!("KODE_HOME resolution failed: {error}"));
        assert_eq!(dir, PathBuf::from(r"C:\scratch\kode-home"));
        let settings = native_user_settings_path_for(
            TargetOsProfile::Windows,
            environment(&[("KODE_HOME", r"C:\scratch\kode-home")]),
        )
        .unwrap_or_else(|error| panic!("KODE_HOME settings path failed: {error}"));
        assert_eq!(
            settings,
            PathBuf::from(r"C:\scratch\kode-home").join("settings.jsonc")
        );
    }

    #[test]
    fn existing_settings_path_prefers_jsonc_and_falls_back_to_legacy_json() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kode-paths-{}-{nanos}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let canonical = dir.join(SETTINGS_FILE_NAME);
        let legacy = dir.join(LEGACY_SETTINGS_FILE_NAME);
        assert_eq!(legacy_settings_fallback_path(&canonical), Some(legacy.clone()));
        assert_eq!(existing_settings_path(&canonical), canonical);
        let _ = std::fs::write(&legacy, b"{}");
        assert_eq!(existing_settings_path(&canonical), legacy);
        let _ = std::fs::write(&canonical, b"// jsonc\n{}");
        assert_eq!(existing_settings_path(&canonical), canonical);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
