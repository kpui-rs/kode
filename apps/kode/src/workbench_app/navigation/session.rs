// @author kongweiguang
#![cfg_attr(
    not(test),
    allow(dead_code, reason = "B/E workspace session restore API exercised by unit tests; startup hook not yet connected.")
)]
#![deny(unsafe_code)]

//! Atomic workspace session restore (`schema_version = 2`) with corrupt/legacy fallback and non-blocking probing.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kode_core::workbench::{JsonValue, JsoncParser};

use super::bookmarks::BookmarkEntry;
use crate::theme::metrics::{LEFT_DOCK, RIGHT_DOCK, TERMINAL_DEFAULT};

/// Current on-disk session schema version. Older or mismatched files fall back cleanly.
pub(crate) const SESSION_SCHEMA_VERSION: u32 = 2;
/// Hard ceiling on `.kode/session.json` size read during startup.
pub(crate) const SESSION_MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Debounced dirty-session auto-save interval in milliseconds.
pub(crate) const SESSION_SAVE_INTERVAL_MS: u64 = 30_000;
/// Default non-blocking probe budget per startup batch in milliseconds.
pub(crate) const SESSION_PROBE_TIMEOUT_MS: u64 = 150;

/// Per-tab editor view state captured inside `WorkspaceSessionSnapshot`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabSessionState {
    pub(crate) path: String,
    pub(crate) cursor_line: u64,
    pub(crate) cursor_col: u64,
    pub(crate) selection: Option<(u64, u64)>,
    pub(crate) scroll_line: u64,
    pub(crate) folds: Vec<u64>,
    pub(crate) preview_mode: Option<String>,
}

/// Optional split-editor state persisted alongside open tabs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EditorSplitSnapshot {
    pub(crate) orientation: String,
    pub(crate) ratio: f32,
    pub(crate) secondary_tabs: Vec<String>,
    pub(crate) secondary_active: Option<String>,
}

/// Persisted side/bottom dock visibility, dimensions, and Outline placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DockLayoutSnapshot {
    pub(crate) left_open: bool,
    pub(crate) left_width: f32,
    pub(crate) right_open: bool,
    pub(crate) right_width: f32,
    pub(crate) bottom_open: bool,
    pub(crate) bottom_height: f32,
    pub(crate) outline_in_project_bottom: bool,
    pub(crate) outline_bottom_height: f32,
}

impl Default for DockLayoutSnapshot {
    fn default() -> Self {
        Self {
            left_open: true,
            left_width: LEFT_DOCK,
            right_open: false,
            right_width: RIGHT_DOCK,
            bottom_open: false,
            bottom_height: TERMINAL_DEFAULT,
            outline_in_project_bottom: false,
            outline_bottom_height: 240.0,
        }
    }
}

/// Complete schema-v2 workspace session snapshot written atomically to `.kode/session.json`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WorkspaceSessionSnapshot {
    pub(crate) schema_version: u32,
    pub(crate) open_tabs: Vec<TabSessionState>,
    pub(crate) split_tree: Option<EditorSplitSnapshot>,
    pub(crate) active_tab_path: Option<String>,
    pub(crate) dock_layout: DockLayoutSnapshot,
    pub(crate) bookmarks: Vec<BookmarkEntry>,
}

impl Default for WorkspaceSessionSnapshot {
    fn default() -> Self {
        Self {
            schema_version: SESSION_SCHEMA_VERSION,
            open_tabs: Vec::new(),
            split_tree: None,
            active_tab_path: None,
            dock_layout: DockLayoutSnapshot::default(),
            bookmarks: Vec::new(),
        }
    }
}

/// Startup reachability outcome for one restored tab path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RestoredTabProbe {
    pub(crate) path: String,
    pub(crate) available: bool,
    pub(crate) greyed_out: bool,
    pub(crate) can_close: bool,
    pub(crate) reason: Option<String>,
}

/// Atomically writes `snapshot` to `path` via a unique temp sibling and rename.
pub(crate) fn save_session_atomic(
    path: &Path,
    snapshot: &WorkspaceSessionSnapshot,
) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("create session dir failed: {e}"))?;
    }
    let json = serialize_session(snapshot);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let temp_name = format!(".kode-session-{}-{nanos}.tmp", std::process::id());
    let temp_path = path
        .parent()
        .map_or_else(|| Path::new(&temp_name).to_path_buf(), |p| p.join(&temp_name));
    let write_res = (|| -> Result<(), String> {
        let mut file = fs::File::create(&temp_path)
            .map_err(|e| format!("create session temp failed: {e}"))?;
        file.write_all(json.as_bytes())
            .map_err(|e| format!("write session temp failed: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("sync session temp failed: {e}"))?;
        drop(file);
        fs::rename(&temp_path, path).map_err(|e| format!("rename session temp failed: {e}"))?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_res
}

/// Reads `.kode/session.json`, degrading gracefully to an empty v2 snapshot on error/mismatch.
#[must_use]
pub(crate) fn load_session_checked(path: &Path) -> WorkspaceSessionSnapshot {
    let Ok(meta) = fs::metadata(path) else {
        return WorkspaceSessionSnapshot::default();
    };
    if !meta.is_file() || meta.len() > SESSION_MAX_BYTES {
        return WorkspaceSessionSnapshot::default();
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return WorkspaceSessionSnapshot::default();
    };
    deserialize_session(&raw).unwrap_or_default()
}

/// Probes restored tab paths within `timeout_budget_ms`, marking missing/timed-out entries greyed.
#[must_use]
pub(crate) fn probe_restorable_tabs(
    tabs: &[TabSessionState],
    exists: impl Fn(&Path) -> bool,
    timeout_budget_ms: u64,
) -> Vec<RestoredTabProbe> {
    let deadline = Instant::now() + Duration::from_millis(timeout_budget_ms);
    tabs.iter()
        .map(|tab| {
            if Instant::now() >= deadline {
                return RestoredTabProbe {
                    path: tab.path.clone(),
                    available: false,
                    greyed_out: true,
                    can_close: true,
                    reason: Some("probe timeout".to_owned()),
                };
            }
            if exists(Path::new(&tab.path)) {
                RestoredTabProbe {
                    path: tab.path.clone(),
                    available: true,
                    greyed_out: false,
                    can_close: true,
                    reason: None,
                }
            } else {
                RestoredTabProbe {
                    path: tab.path.clone(),
                    available: false,
                    greyed_out: true,
                    can_close: true,
                    reason: Some("file not found".to_owned()),
                }
            }
        })
        .collect()
}

/// Probes filesystem paths on a detached worker so offline UNC drives never stall UI startup.
#[allow(dead_code, reason = "Used by native startup restore when wiring async session hydration")]
pub(crate) fn probe_tabs_nonblocking(tabs: Vec<TabSessionState>) -> Vec<RestoredTabProbe> {
    let fallback: Vec<RestoredTabProbe> = tabs
        .iter()
        .map(|tab| RestoredTabProbe {
            path: tab.path.clone(),
            available: false,
            greyed_out: true,
            can_close: true,
            reason: Some("probe pending or unreachable".to_owned()),
        })
        .collect();
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("kode-session-probe".to_owned())
        .spawn(move || {
            let probed = probe_restorable_tabs(
                &tabs,
                |p| fs::metadata(p).is_ok_and(|m| m.is_file()),
                SESSION_PROBE_TIMEOUT_MS,
            );
            let _ = tx.send(probed);
        });
    if spawned.is_err() {
        return fallback;
    }
    rx.recv_timeout(Duration::from_millis(SESSION_PROBE_TIMEOUT_MS))
        .unwrap_or(fallback)
}

/// Serializes `WorkspaceSessionSnapshot` as deterministic UTF-8 JSON without external crates.
#[must_use]
pub(crate) fn serialize_session(snapshot: &WorkspaceSessionSnapshot) -> String {
    let mut out = String::with_capacity(512);
    out.push_str("{\n  \"schema_version\": ");
    out.push_str(&SESSION_SCHEMA_VERSION.to_string());
    out.push_str(",\n  \"active_tab_path\": ");
    write_opt_str(&mut out, snapshot.active_tab_path.as_deref());
    out.push_str(",\n  \"open_tabs\": [");
    for (idx, tab) in snapshot.open_tabs.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_tab(&mut out, tab);
    }
    out.push_str("],\n  \"split_tree\": ");
    write_split(&mut out, snapshot.split_tree.as_ref());
    out.push_str(",\n  \"dock_layout\": ");
    write_dock(&mut out, snapshot.dock_layout);
    out.push_str(",\n  \"bookmarks\": [");
    for (idx, bm) in snapshot.bookmarks.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_bookmark(&mut out, bm);
    }
    out.push_str("]\n}\n");
    out
}

/// Parses a schema-v2 session JSON string, rejecting corrupt or legacy versions cleanly.
#[must_use]
pub(crate) fn deserialize_session(source: &str) -> Option<WorkspaceSessionSnapshot> {
    let root = JsoncParser.parse(source).ok()?;
    let version = root.get("schema_version")?.as_u64()?;
    if version != u64::from(SESSION_SCHEMA_VERSION) {
        return None;
    }
    let active_tab_path = root
        .get("active_tab_path")
        .and_then(JsonValue::as_str)
        .map(str::to_owned);
    let open_tabs = root
        .get("open_tabs")
        .and_then(JsonValue::as_array)
        .map(|arr| arr.iter().filter_map(parse_tab).collect())
        .unwrap_or_default();
    let split_tree = root.get("split_tree").and_then(parse_split);
    let dock_layout = root
        .get("dock_layout")
        .map(parse_dock)
        .unwrap_or_default();
    let bookmarks = root
        .get("bookmarks")
        .and_then(JsonValue::as_array)
        .map(|arr| arr.iter().filter_map(parse_bookmark).collect())
        .unwrap_or_default();
    Some(WorkspaceSessionSnapshot {
        schema_version: SESSION_SCHEMA_VERSION,
        open_tabs,
        split_tree,
        active_tab_path,
        dock_layout,
        bookmarks,
    })
}

fn write_tab(out: &mut String, tab: &TabSessionState) {
    out.push_str("{\"path\":");
    write_json_str(out, &tab.path);
    out.push_str(&format!(
        ",\"cursor_line\":{},\"cursor_col\":{},\"selection\":",
        tab.cursor_line.max(1),
        tab.cursor_col.max(1)
    ));
    match tab.selection {
        Some((a, b)) => out.push_str(&format!("[{a},{b}]")),
        None => out.push_str("null"),
    }
    out.push_str(&format!(",\"scroll_line\":{},\"folds\":[", tab.scroll_line));
    for (i, line) in tab.folds.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&line.to_string());
    }
    out.push_str("],\"preview_mode\":");
    write_opt_str(out, tab.preview_mode.as_deref());
    out.push('}');
}

fn write_split(out: &mut String, split: Option<&EditorSplitSnapshot>) {
    let Some(split) = split else {
        out.push_str("null");
        return;
    };
    let ratio = if split.ratio.is_finite() {
        split.ratio.clamp(0.1, 0.9)
    } else {
        0.5
    };
    out.push_str("{\"orientation\":");
    write_json_str(out, &split.orientation);
    out.push_str(&format!(",\"ratio\":{ratio:.4},\"secondary_tabs\":["));
    for (i, p) in split.secondary_tabs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_json_str(out, p);
    }
    out.push_str("],\"secondary_active\":");
    write_opt_str(out, split.secondary_active.as_deref());
    out.push('}');
}

fn write_dock(out: &mut String, dock: DockLayoutSnapshot) {
    let lw = if dock.left_width.is_finite() { dock.left_width } else { LEFT_DOCK };
    let rw = if dock.right_width.is_finite() { dock.right_width } else { RIGHT_DOCK };
    let bh = if dock.bottom_height.is_finite() { dock.bottom_height } else { TERMINAL_DEFAULT };
    let oh = if dock.outline_bottom_height.is_finite() {
        dock.outline_bottom_height.max(72.0)
    } else {
        240.0
    };
    out.push_str(&format!(
        "{{\"left_open\":{},\"left_width\":{lw:.1},\"right_open\":{},\"right_width\":{rw:.1},\"bottom_open\":{},\"bottom_height\":{bh:.1},\"outline_in_project_bottom\":{},\"outline_bottom_height\":{oh:.1}}}",
        dock.left_open, dock.right_open, dock.bottom_open, dock.outline_in_project_bottom
    ));
}

fn write_bookmark(out: &mut String, bm: &BookmarkEntry) {
    out.push_str("{\"path\":");
    write_json_str(out, &bm.path);
    out.push_str(&format!(",\"line\":{},\"mnemonic\":", bm.line.max(1)));
    match bm.mnemonic {
        Some(ch) => {
            let mut buf = [0_u8; 4];
            write_json_str(out, ch.encode_utf8(&mut buf));
        }
        None => out.push_str("null"),
    }
    out.push_str(",\"label\":");
    write_json_str(out, &bm.label);
    out.push('}');
}

fn parse_tab(val: &JsonValue) -> Option<TabSessionState> {
    let path = val.get("path")?.as_str()?.to_owned();
    let cursor_line = val.get("cursor_line").and_then(JsonValue::as_u64).unwrap_or(1).max(1);
    let cursor_col = val.get("cursor_col").and_then(JsonValue::as_u64).unwrap_or(1).max(1);
    let selection = val.get("selection").and_then(JsonValue::as_array).and_then(|arr| {
        if arr.len() == 2 {
            Some((arr[0].as_u64()?, arr[1].as_u64()?))
        } else {
            None
        }
    });
    let scroll_line = val.get("scroll_line").and_then(JsonValue::as_u64).unwrap_or(0);
    let folds = val
        .get("folds")
        .and_then(JsonValue::as_array)
        .map(|arr| arr.iter().filter_map(JsonValue::as_u64).collect())
        .unwrap_or_default();
    let preview_mode = val
        .get("preview_mode")
        .and_then(JsonValue::as_str)
        .map(str::to_owned);
    Some(TabSessionState {
        path,
        cursor_line,
        cursor_col,
        selection,
        scroll_line,
        folds,
        preview_mode,
    })
}

fn parse_split(val: &JsonValue) -> Option<EditorSplitSnapshot> {
    let orientation = val.get("orientation")?.as_str()?.to_owned();
    let ratio = val
        .get("ratio")
        .and_then(JsonValue::as_f64)
        .filter(|v| v.is_finite())
        .map_or(0.5, |v| (v as f32).clamp(0.1, 0.9));
    let secondary_tabs = val
        .get("secondary_tabs")
        .and_then(JsonValue::as_array)
        .map(|arr| arr.iter().filter_map(JsonValue::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    let secondary_active = val.get("secondary_active").and_then(JsonValue::as_str).map(str::to_owned);
    Some(EditorSplitSnapshot { orientation, ratio, secondary_tabs, secondary_active })
}

fn parse_dock(val: &JsonValue) -> DockLayoutSnapshot {
    let def = DockLayoutSnapshot::default();
    DockLayoutSnapshot {
        left_open: val.get("left_open").and_then(JsonValue::as_bool).unwrap_or(def.left_open),
        left_width: finite_f32(val.get("left_width"), def.left_width),
        right_open: val.get("right_open").and_then(JsonValue::as_bool).unwrap_or(def.right_open),
        right_width: finite_f32(val.get("right_width"), def.right_width),
        bottom_open: val.get("bottom_open").and_then(JsonValue::as_bool).unwrap_or(def.bottom_open),
        bottom_height: finite_f32(val.get("bottom_height"), def.bottom_height),
        outline_in_project_bottom: val
            .get("outline_in_project_bottom")
            .and_then(JsonValue::as_bool)
            .unwrap_or(def.outline_in_project_bottom),
        outline_bottom_height: finite_f32(val.get("outline_bottom_height"), def.outline_bottom_height)
            .max(72.0),
    }
}

fn parse_bookmark(val: &JsonValue) -> Option<BookmarkEntry> {
    let path = val.get("path")?.as_str()?.to_owned();
    let line = val.get("line")?.as_u64()?.max(1);
    let mnemonic = val.get("mnemonic").and_then(JsonValue::as_str).and_then(|s| s.chars().next());
    let label = val.get("label").and_then(JsonValue::as_str).unwrap_or("").to_owned();
    Some(BookmarkEntry::new(path, line, mnemonic, label))
}

fn finite_f32(val: Option<&JsonValue>, fallback: f32) -> f32 {
    val.and_then(JsonValue::as_f64)
        .filter(|v| v.is_finite())
        .map_or(fallback, |v| v as f32)
}

fn write_opt_str(out: &mut String, value: Option<&str>) {
    match value {
        Some(text) => write_json_str(out, text),
        None => out.push_str("null"),
    }
}

fn write_json_str(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}
