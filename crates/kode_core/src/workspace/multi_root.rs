// @author kongweiguang
#![deny(unsafe_code)]

//! Multi-root `.code-workspace` JSONC manifest parsing, validation, and atomic persistence.
//!
//! Reuses `crate::workbench::jsonc::JsoncParser` so zero external JSON dependencies are added.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::workbench::jsonc::{JsonValue, JsoncError, JsoncParser};

/// Maximum workspace folders permitted inside one `.code-workspace` manifest.
pub const MAX_WORKSPACE_ROOTS: usize = 32;

static NEXT_MANIFEST_TMP: AtomicU64 = AtomicU64::new(1);

/// Errors emitted while parsing, validating, or persisting a `.code-workspace` file.
#[non_exhaustive]
#[derive(Debug)]
pub enum MultiRootError {
    Parse(JsoncError),
    Invalid(&'static str),
    Io(io::Error),
}

impl fmt::Display for MultiRootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(err) => write!(f, "workspace manifest JSONC error: {err}"),
            Self::Invalid(msg) => write!(f, "invalid workspace manifest: {msg}"),
            Self::Io(err) => write!(f, "workspace manifest I/O error: {err}"),
        }
    }
}

impl std::error::Error for MultiRootError {}

impl From<JsoncError> for MultiRootError {
    fn from(err: JsoncError) -> Self {
        Self::Parse(err)
    }
}

impl From<io::Error> for MultiRootError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// One resolved root folder entry from a `.code-workspace` manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRootFolder {
    /// Original path string as written in the manifest (relative or absolute).
    pub raw_path: String,
    /// Resolved path relative to the `.code-workspace` parent directory.
    pub resolved_path: PathBuf,
    /// Display name (explicit `name` override or basename of `resolved_path`).
    pub display_name: String,
}

/// Parsed multi-root `.code-workspace` document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiRootWorkspace {
    pub folders: Vec<WorkspaceRootFolder>,
    pub settings: BTreeMap<String, String>,
}

impl MultiRootWorkspace {
    /// Parses a `.code-workspace` JSONC string, resolving relative folder paths against `base_dir`.
    pub fn parse_jsonc(source: &str, base_dir: &Path) -> Result<Self, MultiRootError> {
        let root = JsoncParser.parse(source)?;
        if root.as_object().is_none() {
            return Err(MultiRootError::Invalid("root must be a JSON object"));
        }
        let folders_arr = root
            .get("folders")
            .and_then(JsonValue::as_array)
            .ok_or(MultiRootError::Invalid("missing folders array"))?;
        if folders_arr.len() > MAX_WORKSPACE_ROOTS {
            return Err(MultiRootError::Invalid("too many workspace folders"));
        }
        let mut folders = Vec::with_capacity(folders_arr.len());
        for entry in folders_arr {
            let raw = entry
                .get("path")
                .and_then(JsonValue::as_str)
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .ok_or(MultiRootError::Invalid("folder entry missing non-empty path"))?;
            let path_buf = PathBuf::from(raw);
            let resolved_path = if path_buf.is_absolute() {
                path_buf
            } else {
                base_dir.join(path_buf)
            };
            let explicit_name = entry
                .get("name")
                .and_then(JsonValue::as_str)
                .map(str::trim)
                .filter(|n| !n.is_empty());
            let display_name = explicit_name.map_or_else(
                || {
                    resolved_path
                        .file_name()
                        .map_or_else(|| raw.to_owned(), |n| n.to_string_lossy().into_owned())
                },
                ToOwned::to_owned,
            );
            folders.push(WorkspaceRootFolder {
                raw_path: raw.to_owned(),
                resolved_path,
                display_name,
            });
        }
        let mut settings = BTreeMap::new();
        if let Some(obj) = root.get("settings").and_then(JsonValue::as_object) {
            for (k, v) in obj {
                settings.insert(k.clone(), json_scalar_preview(v));
            }
        }
        Ok(Self { folders, settings })
    }

    /// Loads and parses a `.code-workspace` file from disk.
    pub fn load(manifest_path: &Path) -> Result<Self, MultiRootError> {
        let base_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
        let raw = fs::read_to_string(manifest_path)?;
        Self::parse_jsonc(&raw, base_dir)
    }

    /// Encodes the workspace manifest back to deterministic JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\n  \"folders\": [\n");
        for (idx, folder) in self.folders.iter().enumerate() {
            let comma = if idx + 1 < self.folders.len() { "," } else { "" };
            let _ = write!(out, "    {{ \"path\": \"{}\"", escape_json(&folder.raw_path));
            let _ = write!(out, ", \"name\": \"{}\"", escape_json(&folder.display_name));
            let _ = writeln!(out, " }}{comma}");
        }
        out.push_str("  ]\n}\n");
        out
    }

    /// Saves the workspace manifest atomically via sibling temp file, `sync_all`, and rename.
    pub fn save_atomic(&self, manifest_path: &Path) -> Result<(), MultiRootError> {
        if let Some(parent) = manifest_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let seq = NEXT_MANIFEST_TMP.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(
            ".{}.tmp-{}-{seq}",
            manifest_path
                .file_name()
                .map_or("workspace", |n| n.to_str().unwrap_or("workspace")),
            std::process::id()
        );
        let tmp_path = manifest_path.with_file_name(tmp_name);
        let payload = self.to_json();
        {
            let mut file = File::create(&tmp_path)?;
            file.write_all(payload.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, manifest_path)?;
        Ok(())
    }

    /// Returns whether `path` carries the `.code-workspace` extension (case-insensitive).
    #[must_use]
    pub fn is_manifest_path(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("code-workspace"))
    }
}

fn json_scalar_preview(value: &JsonValue) -> String {
    if let Some(s) = value.as_str() {
        return s.to_owned();
    }
    if let Some(b) = value.as_bool() {
        return b.to_string();
    }
    if let Some(n) = value.as_u64() {
        return n.to_string();
    }
    if let Some(f) = value.as_f64() {
        return f.to_string();
    }
    String::new()
}

fn escape_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_code_workspace_jsonc_with_comments_and_relative_paths() {
        let base = Path::new("C:/projects/monorepo");
        let raw = r#"{
            // Multi-root workspace config
            "folders": [
                { "path": "crates/core", "name": "Core" },
                { "path": "../shared-lib" },
            ],
            "settings": {
                "editor.tabSize": 4,
            }
        }"#;
        let ws = MultiRootWorkspace::parse_jsonc(raw, base)
            .unwrap_or_else(|e| panic!("manifest parse failed: {e}"));
        assert_eq!(ws.folders.len(), 2);
        assert_eq!(ws.folders[0].display_name, "Core");
        assert_eq!(ws.folders[0].resolved_path, base.join("crates/core"));
        assert_eq!(ws.folders[1].display_name, "shared-lib");
        assert_eq!(ws.settings.get("editor.tabSize").map(String::as_str), Some("4"));
        assert!(MultiRootWorkspace::is_manifest_path(Path::new("demo.code-workspace")));
        assert!(!MultiRootWorkspace::is_manifest_path(Path::new("demo.json")));
    }

    #[test]
    fn rejects_invalid_manifest_and_round_trips_atomically() {
        assert!(MultiRootWorkspace::parse_jsonc("[]", Path::new(".")).is_err());
        assert!(
            MultiRootWorkspace::parse_jsonc("{\"folders\":[{\"path\":\"  \"}]}", Path::new("."))
                .is_err()
        );
        let dir = std::env::temp_dir().join(format!("kode-p7-mrw-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("test.code-workspace");
        let ws = MultiRootWorkspace::parse_jsonc(
            "{\"folders\":[{\"path\":\"app\",\"name\":\"App\"}]}",
            &dir,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        ws.save_atomic(&path).unwrap_or_else(|e| panic!("{e}"));
        let reloaded = MultiRootWorkspace::load(&path).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(reloaded.folders.len(), 1);
        assert_eq!(reloaded.folders[0].display_name, "App");
        let _ = fs::remove_dir_all(&dir);
    }
}
