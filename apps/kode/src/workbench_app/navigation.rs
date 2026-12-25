// @author kongweiguang
#![deny(unsafe_code)]

//! Navigation history, bookmarks, related-file resolution, clickable links, and session restore v2.

pub(crate) mod bookmarks;
pub(crate) mod history;
pub(crate) mod links;
pub(crate) mod related;
pub(crate) mod session;

#[cfg(test)]
mod tests;

#[allow(unused_imports, reason = "Re-exported module surface for Wave F consumers")]
pub(crate) use self::bookmarks::{BOOKMARK_GUTTER_ICON_PX, BookmarkEntry, BookmarkStore};
#[allow(unused_imports, reason = "Re-exported module surface for Wave F consumers")]
pub(crate) use self::history::{
    MAX_NAV_HISTORY_ENTRIES, NAV_DEDUP_LINE_TOLERANCE, NavEntry, NavHistory, NavReason,
    extract_three_line_snippet,
};
#[allow(unused_imports, reason = "Re-exported module surface for Wave F consumers")]
pub(crate) use self::links::{ClickableLink, detect_links_in_line, link_at_byte};
#[allow(unused_imports, reason = "Re-exported module surface for Wave F consumers")]
pub(crate) use self::related::{find_related_file, related_candidates};
#[allow(unused_imports, reason = "Re-exported module surface for Wave F consumers")]
pub(crate) use self::session::{
    DockLayoutSnapshot, EditorSplitSnapshot, RestoredTabProbe, SESSION_MAX_BYTES,
    SESSION_SAVE_INTERVAL_MS, SESSION_SCHEMA_VERSION, TabSessionState, WorkspaceSessionSnapshot,
    load_session_checked, probe_restorable_tabs, save_session_atomic,
};
