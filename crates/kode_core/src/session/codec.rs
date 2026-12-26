// @author kongweiguang
#![deny(unsafe_code)]

//! Zero-dependency JSON codec and atomic disk persistence for workspace sessions
//! and hot-exit drafts, reusing `crate::workbench::jsonc::JsoncParser`.

use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    DockLayoutSnapshot, HotExitDraft, MAX_HOT_EXIT_DRAFTS, MAX_SNAPSHOT_TABS,
    SESSION_SCHEMA_VERSION, SessionTabSnapshot, SplitLayoutSnapshot, WorkspaceSessionSnapshot,
    normalize_workspace_path,
};
use crate::workbench::jsonc::{JsonValue, JsoncError, JsoncParser};

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(1);

/// Errors emitted while encoding, decoding, validating, or persisting session data.
#[non_exhaustive]
#[derive(Debug)]
pub enum SessionCodecError {
    /// JSON syntax or depth/size limits failed inside `JsoncParser`.
    Parse(JsoncError),
    /// Schema shape or invariant validation failed.
    Invalid(&'static str),
    /// Snapshot `version` does not match `SESSION_SCHEMA_VERSION`.
    UnsupportedVersion(u64),
    /// Filesystem I/O failed during read, sync, or atomic rename.
    Io(io::Error),
}

impl fmt::Display for SessionCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(err) => write!(f, "session JSON parse error: {err}"),
            Self::Invalid(msg) => write!(f, "invalid session snapshot: {msg}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported session schema version: {v}"),
            Self::Io(err) => write!(f, "session I/O error: {err}"),
        }
    }
}

impl std::error::Error for SessionCodecError {}

impl From<JsoncError> for SessionCodecError {
    fn from(err: JsoncError) -> Self {
        Self::Parse(err)
    }
}

impl From<io::Error> for SessionCodecError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Encodes `snapshot` to compact, human-readable JSON omitting default optional fields.
#[must_use]
pub fn encode_snapshot(snapshot: &WorkspaceSessionSnapshot) -> String {
    let mut out = String::with_capacity(512);
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "  \"version\": {},", snapshot.version);
    let _ = writeln!(out, "  \"root\": \"{}\",", escape_json(&snapshot.root_path));
    if let Some(active) = snapshot.active_tab {
        let _ = writeln!(out, "  \"activeTab\": {active},");
    }
    let _ = writeln!(out, "  \"docks\": {{");
    let _ = writeln!(
        out,
        "    \"leftOpen\": {}, \"leftWidth\": {}, \"rightOpen\": {}, \"rightWidth\": {}, \"bottomOpen\": {}, \"bottomHeight\": {}",
        snapshot.docks.left_open,
        sanitize_pos(snapshot.docks.left_width_px, 260.0),
        snapshot.docks.right_open,
        sanitize_pos(snapshot.docks.right_width_px, 260.0),
        snapshot.docks.bottom_open,
        sanitize_pos(snapshot.docks.bottom_height_px, 220.0),
    );
    let _ = writeln!(out, "  }},");
    if let Some(panel) = snapshot.bottom_active_panel.as_deref() {
        let _ = writeln!(out, "  \"bottomActivePanel\": \"{}\",", escape_json(panel));
    }
    if let Some(split) = snapshot.split {
        let sec = split
            .secondary_tab_index
            .map_or_else(|| "null".to_owned(), |i| i.to_string());
        let _ = writeln!(
            out,
            "  \"split\": {{ \"ratio\": {}, \"vertical\": {}, \"secondaryTab\": {sec} }},",
            split.split_ratio.clamp(0.1, 0.9),
            split.vertical
        );
    }
    let _ = writeln!(out, "  \"tabs\": [");
    for (idx, tab) in snapshot.tabs.iter().take(MAX_SNAPSHOT_TABS).enumerate() {
        let comma = if idx + 1 < snapshot.tabs.len().min(MAX_SNAPSHOT_TABS) {
            ","
        } else {
            ""
        };
        let pinned = if tab.pinned { ", \"pinned\": true" } else { "" };
        let folded = if tab.folded_lines.is_empty() {
            String::new()
        } else {
            let list = tab
                .folded_lines
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",");
            format!(", \"foldedLines\": [{list}]")
        };
        let _ = writeln!(
            out,
            "    {{ \"path\": \"{}\", \"untitled\": {}, \"title\": \"{}\", \"line\": {}, \"col\": {}, \"scrollTop\": {}, \"scrollLeft\": {}{pinned}{folded} }}{comma}",
            escape_json(&tab.path),
            tab.is_untitled,
            escape_json(&tab.title),
            tab.cursor_line.max(1),
            tab.cursor_col.max(1),
            sanitize_non_neg(tab.scroll_top_px),
            sanitize_non_neg(tab.scroll_left_px),
        );
    }
    let _ = writeln!(out, "  ]");
    out.push_str("}\n");
    out
}

/// Decodes and validates a serialized `WorkspaceSessionSnapshot` via `JsoncParser`.
pub fn decode_snapshot(raw: &str) -> Result<WorkspaceSessionSnapshot, SessionCodecError> {
    let root = JsoncParser.parse(raw)?;
    let version = root
        .get("version")
        .and_then(JsonValue::as_u64)
        .ok_or(SessionCodecError::Invalid("missing version"))?;
    if version != u64::from(SESSION_SCHEMA_VERSION) {
        return Err(SessionCodecError::UnsupportedVersion(version));
    }
    let root_path = root
        .get("root")
        .and_then(JsonValue::as_str)
        .map(normalize_workspace_path)
        .ok_or(SessionCodecError::Invalid("missing root"))?;
    let docks = decode_docks(root.get("docks"));
    let bottom_active_panel = root
        .get("bottomActivePanel")
        .and_then(JsonValue::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let split = decode_split(root.get("split"))?;
    let tabs = decode_tabs(root.get("tabs"))?;
    let active_tab = match root.get("activeTab") {
        Some(v) => {
            let idx = v
                .as_u64()
                .ok_or(SessionCodecError::Invalid("activeTab must be integer"))?
                as usize;
            if idx >= tabs.len() {
                return Err(SessionCodecError::Invalid("activeTab out of bounds"));
            }
            Some(idx)
        }
        None => None,
    };
    if let Some(sp) = split
        && sp.secondary_tab_index.is_some_and(|i| i >= tabs.len())
    {
        return Err(SessionCodecError::Invalid("secondaryTab out of bounds"));
    }
    Ok(WorkspaceSessionSnapshot {
        version: SESSION_SCHEMA_VERSION,
        root_path,
        active_tab,
        tabs,
        split,
        docks,
        bottom_active_panel,
        hot_exit_drafts: Vec::new(),
    })
}

/// Writes `snapshot` atomically via unique sibling `.tmp`, `sync_all`, and `rename`.
pub fn save_snapshot_atomic(
    path: &Path,
    snapshot: &WorkspaceSessionSnapshot,
) -> Result<(), SessionCodecError> {
    let json = encode_snapshot(snapshot);
    write_bytes_atomic(path, json.as_bytes())
}

/// Reads and validates a `WorkspaceSessionSnapshot` from disk.
pub fn load_snapshot(path: &Path) -> Result<WorkspaceSessionSnapshot, SessionCodecError> {
    let raw = fs::read_to_string(path)?;
    decode_snapshot(&raw)
}

/// Persists one hot-exit draft atomically under `drafts_dir/<draft_id>.draft.json`.
pub fn write_hot_exit_draft_atomic(
    drafts_dir: &Path,
    draft: &HotExitDraft,
) -> Result<(), SessionCodecError> {
    validate_draft_id(&draft.draft_id)?;
    let target = draft
        .target_path
        .as_deref()
        .map_or_else(|| "null".to_owned(), |p| format!("\"{}\"", escape_json(p)));
    let payload = format!(
        "{{\n  \"id\": \"{}\",\n  \"target\": {target},\n  \"title\": \"{}\",\n  \"savedRev\": {},\n  \"currentRev\": {},\n  \"content\": \"{}\"\n}}\n",
        escape_json(&draft.draft_id),
        escape_json(&draft.title),
        draft.saved_revision,
        draft.current_revision,
        escape_json(&draft.content),
    );
    let path = drafts_dir.join(format!("{}.draft.json", draft.draft_id));
    write_bytes_atomic(&path, payload.as_bytes())
}

/// Loads up to `MAX_HOT_EXIT_DRAFTS` valid hot-exit drafts from `drafts_dir`.
pub fn load_hot_exit_drafts(drafts_dir: &Path) -> Result<Vec<HotExitDraft>, SessionCodecError> {
    if !drafts_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut drafts = Vec::new();
    for entry in fs::read_dir(drafts_dir)? {
        if drafts.len() >= MAX_HOT_EXIT_DRAFTS {
            break;
        }
        let entry = entry?;
        let name = entry.file_name();
        if !name.to_string_lossy().ends_with(".draft.json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(entry.path()) else {
            continue;
        };
        if let Ok(draft) = decode_hot_exit_draft(&raw) {
            drafts.push(draft);
        }
    }
    drafts.sort_by(|a, b| a.draft_id.cmp(&b.draft_id));
    Ok(drafts)
}

/// Deletes one persisted hot-exit draft after save or explicit discard.
pub fn remove_hot_exit_draft(drafts_dir: &Path, draft_id: &str) -> Result<(), SessionCodecError> {
    validate_draft_id(draft_id)?;
    let path = drafts_dir.join(format!("{draft_id}.draft.json"));
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(SessionCodecError::Io(err)),
    }
}

fn decode_hot_exit_draft(raw: &str) -> Result<HotExitDraft, SessionCodecError> {
    let obj = JsoncParser.parse(raw)?;
    let draft_id = obj
        .get("id")
        .and_then(JsonValue::as_str)
        .ok_or(SessionCodecError::Invalid("missing draft id"))?
        .to_owned();
    validate_draft_id(&draft_id)?;
    let target_path = obj
        .get("target")
        .and_then(JsonValue::as_str)
        .map(ToOwned::to_owned);
    let title = obj
        .get("title")
        .and_then(JsonValue::as_str)
        .unwrap_or(&draft_id)
        .to_owned();
    let content = obj
        .get("content")
        .and_then(JsonValue::as_str)
        .ok_or(SessionCodecError::Invalid("missing draft content"))?
        .to_owned();
    let saved_revision = obj.get("savedRev").and_then(JsonValue::as_u64).unwrap_or(0);
    let current_revision = obj
        .get("currentRev")
        .and_then(JsonValue::as_u64)
        .unwrap_or(saved_revision);
    Ok(HotExitDraft {
        draft_id,
        target_path,
        title,
        content,
        saved_revision,
        current_revision,
    })
}

fn decode_docks(value: Option<&JsonValue>) -> DockLayoutSnapshot {
    let def = DockLayoutSnapshot::default();
    let Some(obj) = value else {
        return def;
    };
    DockLayoutSnapshot {
        left_open: obj.get("leftOpen").and_then(JsonValue::as_bool).unwrap_or(def.left_open),
        left_width_px: obj.get("leftWidth").and_then(JsonValue::as_f64).map_or(def.left_width_px, |v| sanitize_pos(v, def.left_width_px)),
        right_open: obj.get("rightOpen").and_then(JsonValue::as_bool).unwrap_or(def.right_open),
        right_width_px: obj.get("rightWidth").and_then(JsonValue::as_f64).map_or(def.right_width_px, |v| sanitize_pos(v, def.right_width_px)),
        bottom_open: obj.get("bottomOpen").and_then(JsonValue::as_bool).unwrap_or(def.bottom_open),
        bottom_height_px: obj.get("bottomHeight").and_then(JsonValue::as_f64).map_or(def.bottom_height_px, |v| sanitize_pos(v, def.bottom_height_px)),
    }
}

fn decode_split(value: Option<&JsonValue>) -> Result<Option<SplitLayoutSnapshot>, SessionCodecError> {
    let Some(obj) = value else {
        return Ok(None);
    };
    let ratio = obj
        .get("ratio")
        .and_then(JsonValue::as_f64)
        .ok_or(SessionCodecError::Invalid("missing split ratio"))?;
    if !ratio.is_finite() || ratio <= 0.05 || ratio >= 0.95 {
        return Err(SessionCodecError::Invalid("split ratio out of range"));
    }
    let vertical = obj.get("vertical").and_then(JsonValue::as_bool).unwrap_or(true);
    let secondary_tab_index = obj
        .get("secondaryTab")
        .and_then(JsonValue::as_u64)
        .map(|i| i as usize);
    Ok(Some(SplitLayoutSnapshot {
        split_ratio: ratio,
        vertical,
        secondary_tab_index,
    }))
}

fn decode_tabs(value: Option<&JsonValue>) -> Result<Vec<SessionTabSnapshot>, SessionCodecError> {
    let Some(arr) = value.and_then(JsonValue::as_array) else {
        return Ok(Vec::new());
    };
    let mut tabs = Vec::with_capacity(arr.len().min(MAX_SNAPSHOT_TABS));
    for item in arr.iter().take(MAX_SNAPSHOT_TABS) {
        let path = item.get("path").and_then(JsonValue::as_str).unwrap_or("").to_owned();
        let is_untitled = item.get("untitled").and_then(JsonValue::as_bool).unwrap_or(false);
        let title = item.get("title").and_then(JsonValue::as_str).unwrap_or(&path).to_owned();
        let cursor_line = item.get("line").and_then(JsonValue::as_u64).unwrap_or(1).max(1);
        let cursor_col = item.get("col").and_then(JsonValue::as_u64).unwrap_or(1).max(1);
        let scroll_top_px = item.get("scrollTop").and_then(JsonValue::as_f64).map_or(0.0, sanitize_non_neg);
        let scroll_left_px = item.get("scrollLeft").and_then(JsonValue::as_f64).map_or(0.0, sanitize_non_neg);
        let pinned = item.get("pinned").and_then(JsonValue::as_bool).unwrap_or(false);
        let folded_lines = item
            .get("foldedLines")
            .and_then(JsonValue::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(JsonValue::as_u64)
                    .filter(|&line| line > 0)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        tabs.push(SessionTabSnapshot {
            path,
            is_untitled,
            title,
            cursor_line,
            cursor_col,
            scroll_top_px,
            scroll_left_px,
            pinned,
            folded_lines,
        });
    }
    Ok(tabs)
}

fn validate_draft_id(id: &str) -> Result<(), SessionCodecError> {
    if id.is_empty()
        || id.len() > 128
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    {
        return Err(SessionCodecError::Invalid("unsafe draft id"));
    }
    Ok(())
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), SessionCodecError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("session.json");
    let tmp = path.with_file_name(format!("{name}.{}.{seq}.tmp", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(SessionCodecError::Io(err));
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(SessionCodecError::Io(err));
    }
    Ok(())
}

fn sanitize_non_neg(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

fn sanitize_pos(v: f64, fallback: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { fallback }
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
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}
