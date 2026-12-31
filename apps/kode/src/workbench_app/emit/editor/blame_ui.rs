// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "WP-E5 Gutter Blame (176px) and Inline EOL Blame (900ms) emitters wired with Ctrl+Alt+Shift+A"
)]

//! `176px` Gutter Blame slot (`Ctrl+Alt+Shift+A`) and `900ms` delayed Inline EOL Blame Hover Card.
//!
//! Frozen editor left-gutter slot order:
//! `[Blame (176px, optional)] -> [Fold Chevron (14px)] -> [Diag Dot (8px)] -> [Line Number (auto)] -> [Git Gutter Bar (3px visual / 7px hit)]`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kode_git::{BLAME_IDLE_REFRESH_MS, BlameLineInfo};
use kpui::prelude::{NodeKey, SlotWriter};

use crate::workbench_app::emit::common::RenderContext;
use crate::workbench_app::emit::overlays::blame_popover::BlamePopoverState;
use crate::workbench_app::messages::WorkbenchState;

/// Timestamped per-line blame snapshot `(line_number_1based, info, fetched_epoch_secs)`.
pub(crate) type BlameLines = Vec<(u64, BlameLineInfo, i64)>;
type BlameCacheEntry = (String, u64, BlameLines);

/// Multi-repo blame execution target `(repo_root, repo_rel_path, display_path, doc_rev)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveBlameTarget {
    pub(crate) repo_root: PathBuf,
    pub(crate) repo_rel_path: String,
    pub(crate) display_path: String,
    pub(crate) doc_rev: u64,
}

/// Resolves the active editor document's owning Git sub-repository and repo-relative path.
///
/// Prefers `git_multi.repos` via `repo_owning_path`, falling back to the primary repository
/// when single-repo discovery has not populated `git_multi.repos` yet.
#[must_use]
pub(crate) fn resolve_active_blame_target(state: &WorkbenchState) -> Option<ActiveBlameTarget> {
    let c = state.controller.try_borrow().ok()?;
    let buf = c.active_tab()?.buffer();
    let tab_path = buf.metadata().path()?.to_path_buf();
    let raw_display = c.active_display_path()?;
    let display_path = raw_display.replace('\\', "/");
    if display_path.is_empty() || display_path.starts_with("untitled") {
        return None;
    }
    let ws_root = PathBuf::from(c.workspace_root_str());
    let abs_path = if tab_path.is_absolute() {
        tab_path
    } else {
        ws_root.join(&display_path)
    };
    if let Some(owner) = kode_git::repo_owning_path(c.discovered_repos(), &abs_path) {
        let repo_root = owner.dirs.worktree_root.clone();
        let repo_rel_path = strip_repo_prefix(&abs_path, &repo_root)?;
        return Some(ActiveBlameTarget {
            repo_root,
            repo_rel_path,
            display_path,
            doc_rev: buf.revision().raw(),
        });
    }
    if c.discovered_repos().is_empty() && c.is_git_repo() {
        return Some(ActiveBlameTarget {
            repo_root: ws_root,
            repo_rel_path: display_path.clone(),
            display_path,
            doc_rev: buf.revision().raw(),
        });
    }
    if let Ok(resolved) = kode_git::resolve_git_dirs_in_ancestors(&abs_path) {
        let repo_root = resolved.worktree_root;
        let repo_rel_path = strip_repo_prefix(&abs_path, &repo_root)?;
        return Some(ActiveBlameTarget {
            repo_root,
            repo_rel_path,
            display_path,
            doc_rev: buf.revision().raw(),
        });
    }
    None
}

fn strip_repo_prefix(abs_file: &Path, repo_root: &Path) -> Option<String> {
    let norm_file = kode_core::format_display_path(abs_file).replace('\\', "/");
    let norm_root = kode_core::format_display_path(repo_root).replace('\\', "/");
    let root_trim = norm_root.trim_end_matches('/');
    let rel = if cfg!(windows) {
        let file_lower = norm_file.to_ascii_lowercase();
        let root_lower = root_trim.to_ascii_lowercase();
        let prefix = format!("{root_lower}/");
        file_lower
            .strip_prefix(&prefix)
            .map(|rest| &norm_file[norm_file.len() - rest.len()..])?
    } else {
        let prefix = format!("{root_trim}/");
        norm_file.strip_prefix(&prefix)?
    };
    (!rel.is_empty()).then(|| rel.to_owned())
}

/// Cached `(repo_rel_path, doc_rev)` blame payload preventing redundant subprocesses and cross-file leaks.
#[derive(Debug, Default)]
struct BlameCacheInner {
    generation: u64,
    in_flight: Option<(String, u64, u64)>,
    cached: Option<BlameCacheEntry>,
    active_path: Option<String>,
    popover: Option<BlamePopoverState>,
}

/// Cloneable thread-safe blame cache stored alongside `GutterAsyncState`.
#[derive(Clone, Debug, Default)]
pub(crate) struct BlameCacheState {
    inner: Arc<Mutex<BlameCacheInner>>,
}

impl BlameCacheState {
    /// Returns the open anchored blame commit popover snapshot, if any.
    #[must_use]
    pub(crate) fn popover(&self) -> Option<BlamePopoverState> {
        self.inner.lock().ok().and_then(|g| g.popover.clone())
    }

    /// Stores or clears the open anchored blame commit popover snapshot.
    pub(crate) fn set_popover(&self, popover: Option<BlamePopoverState>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.popover = popover;
        }
    }
    /// Returns cached lines immediately when `(rel_path, doc_rev)` already matches.
    pub(crate) fn lookup_cached(
        &self,
        rel_path: &str,
        doc_rev: u64,
    ) -> Option<Vec<(u64, BlameLineInfo, i64)>> {
        let mut guard = self.inner.lock().ok()?;
        let (path_owned, out) = {
            let (p, rev, lines) = guard.cached.as_ref()?;
            if p != rel_path || *rev != doc_rev {
                return None;
            }
            (p.clone(), lines.clone())
        };
        guard.active_path = Some(path_owned);
        Some(out)
    }

    /// Marks `(rel_path, doc_rev)` in-flight and returns its fencing generation, or `None` if active.
    pub(crate) fn begin_in_flight(&self, rel_path: &str, doc_rev: u64) -> Option<u64> {
        let mut guard = self.inner.lock().ok()?;
        if guard
            .in_flight
            .as_ref()
            .is_some_and(|(p, r, _)| p == rel_path && *r == doc_rev)
        {
            return None;
        }
        let req_gen = guard.generation;
        guard.in_flight = Some((rel_path.to_owned(), doc_rev, req_gen));
        Some(req_gen)
    }

    /// Clears the in-flight marker when a worker completes and reports whether `req_gen` is still current.
    pub(crate) fn finish_in_flight(&self, rel_path: &str, doc_rev: u64, req_gen: u64) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        if guard
            .in_flight
            .as_ref()
            .is_some_and(|(p, r, g)| p == rel_path && *r == doc_rev && *g == req_gen)
        {
            guard.in_flight = None;
        }
        guard.generation == req_gen
    }

    /// Stores completed blame lines under `(rel_path, doc_rev)` and tags `active_path` when `activate` is true.
    pub(crate) fn store_with_activation(
        &self,
        rel_path: &str,
        doc_rev: u64,
        lines: Vec<(u64, BlameLineInfo, i64)>,
        activate: bool,
    ) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.cached = Some((rel_path.to_owned(), doc_rev, lines));
            if activate {
                guard.active_path = Some(rel_path.to_owned());
            }
        }
    }

    /// Stores completed blame lines under `(rel_path, doc_rev)` and marks `active_path` immediately.
    #[cfg(test)]
    pub(crate) fn store(&self, rel_path: &str, doc_rev: u64, lines: Vec<(u64, BlameLineInfo, i64)>) {
        self.store_with_activation(rel_path, doc_rev, lines, true);
    }

    /// Advances the fencing generation and detaches the active visible blame path while keeping cache warm.
    pub(crate) fn clear_active(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.generation = guard.generation.wrapping_add(1);
            guard.in_flight = None;
            guard.active_path = None;
        }
    }

    /// Returns `true` only when the currently populated `blame_lines` belong to `active_path`.
    #[must_use]
    pub(crate) fn matches_active_path(&self, active_path: &str) -> bool {
        let norm = active_path.replace('\\', "/");
        if norm.is_empty() {
            return false;
        }
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.active_path.as_deref().map(|p| p == norm))
            .unwrap_or(false)
    }

    /// Returns the cached `(rel_path, doc_rev)` key for unit test assertions.
    #[cfg(test)]
    pub(crate) fn cached_key(&self) -> Option<(String, u64)> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.cached.as_ref().map(|(p, r, _)| (p.clone(), *r)))
    }
}

#[cfg(test)]
pub(crate) use crate::workbench_app::chrome::tokens::GUTTER_BLAME_WIDTH_PX;
/// Hover delay before surfacing the rich Inline EOL Blame Hover Card (ms).
pub(crate) const EOL_BLAME_HOVER_DELAY_MS: u64 = 900;
/// Hide grace period after pointer exits the ghost text or Hover Card (ms).
pub(crate) const EOL_BLAME_HIDE_DELAY_MS: u64 = 160;
/// Idle debounce window matching `kode_git::BLAME_IDLE_REFRESH_MS` (ms).
pub(crate) const BLAME_IDLE_DEBOUNCE_MS: u64 = BLAME_IDLE_REFRESH_MS;

/// Formats a compact single-line Inline EOL Blame ghost label: `Alice, 2d ago · summary`.
#[must_use]
pub(crate) fn format_inline_eol_blame(info: &BlameLineInfo, now_epoch_secs: i64) -> String {
    if info.is_uncommitted() {
        return "You, uncommitted · Not Committed Yet".to_owned();
    }
    let rel = format_relative_age(info.author_time_secs, now_epoch_secs);
    let author = truncate_author(&info.author, 16);
    let summary = truncate_author(&info.summary, 42);
    format!("{author}, {rel} · {summary}")
}

/// Formats a compact single-line label for the `176px` Gutter Blame slot.
#[must_use]
pub(crate) fn format_gutter_blame_cell(info: &BlameLineInfo, now_epoch_secs: i64) -> String {
    if info.is_uncommitted() {
        return "You · uncommitted".to_owned();
    }
    let rel = format_relative_age(info.author_time_secs, now_epoch_secs);
    let author = truncate_author(&info.author, 12);
    format!("{author} · {rel}")
}

/// Returns normalized `[0.15, 1.0]` recency intensity for the `3px` age stripe (newer = brighter).
#[must_use]
pub(crate) fn blame_age_intensity(author_time_secs: i64, now_epoch_secs: i64) -> f32 {
    let age_secs = now_epoch_secs.saturating_sub(author_time_secs).max(0) as f32;
    let one_year = 365.0 * 86_400.0;
    let ratio = (age_secs / one_year).clamp(0.0, 1.0);
    1.0 - ratio * 0.85
}

/// Emits trailing EOL inline blame ghost text **only** on the active caret line.
pub(crate) fn emit_active_line_eol_blame(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    line_number: u64,
    active: bool,
) {
    if !active || !context.shell.w6.blame_visible {
        return;
    }
    if !context
        .shell
        .w6
        .git_gutter_sync
        .blame_matches_active(&context.view.active_path)
    {
        return;
    }
    let Some((_, info, now_secs)) = context
        .shell
        .w6
        .blame_lines
        .iter()
        .find(|(ln, _, _)| *ln == line_number)
    else {
        return;
    };
    let label = format!("      {}", format_inline_eol_blame(info, *now_secs));
    writer.text_styled(node, context.styles.text.dim, &label);
}

/// Emits the `176px` Gutter Blame cell for one visible line.
pub(crate) fn emit_gutter_blame_cell(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    info: &BlameLineInfo,
    now_epoch_secs: i64,
) {
    let label = format_gutter_blame_cell(info, now_epoch_secs);
    let style = if info.is_uncommitted() {
        context.styles.text.accent
    } else {
        context.styles.text.dim
    };
    writer.text_styled(node, style, &label);
}

/// Emits the `900ms` delayed Inline EOL Blame Hover Card with OID, summary, and diff snippet.
pub(crate) fn emit_eol_blame_hover_card(
    writer: &mut SlotWriter,
    context: &RenderContext<'_>,
    node: NodeKey,
    info: &BlameLineInfo,
    diff_preview_lines: &[String],
) {
    let short_oid = info.oid.as_str().get(..8).unwrap_or(info.oid.as_str());
    writer.container(node, context.styles.shell.dock.commit_footer, |w| {
        let header = format!("{short_oid}  {}", info.author);
        w.text_styled(node.child(1), context.styles.text.title, &header);
        w.text_styled(node.child(2), context.styles.text.body, &info.summary);
        for (idx, line) in diff_preview_lines.iter().take(8).enumerate() {
            w.text_styled(node.child(10 + idx as u64), context.styles.text.dim, line);
        }
    });
}

pub(crate) fn format_relative_age(author_time_secs: i64, now_epoch_secs: i64) -> String {
    let delta = now_epoch_secs.saturating_sub(author_time_secs).max(0);
    if delta < 60 {
        "just now".to_owned()
    } else if delta < 3_600 {
        format!("{}m ago", delta / 60)
    } else if delta < 86_400 {
        format!("{}h ago", delta / 3_600)
    } else if delta < 30 * 86_400 {
        format!("{}d ago", delta / 86_400)
    } else if delta < 365 * 86_400 {
        format!("{}mo ago", delta / (30 * 86_400))
    } else {
        format!("{}y ago", delta / (365 * 86_400))
    }
}

pub(crate) fn truncate_author(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_inline_eol_blame_and_age_intensity() {
        let porcelain = concat!(
            "1234567890abcdef1234567890abcdef12345678 1 1 1\n",
            "author Alice\n",
            "author-time 1000\n",
            "summary fix: diff viewport clipping\n",
            "filename src/lib.rs\n",
            "\tpub fn main() {}\n",
        );
        let parsed = kode_git::parse_blame_porcelain(porcelain);
        let info = parsed
            .first()
            .unwrap_or_else(|| panic!("expected parsed blame line"));
        let ghost = format_inline_eol_blame(info, 1_000 + 2 * 86_400);
        assert!(ghost.contains("Alice, 2d ago · "), "got {ghost}");
        assert!(ghost.contains("fix: diff viewport clipping"), "got {ghost}");
        assert!(format_inline_eol_blame(&BlameLineInfo::uncommitted(), 5_000).contains("uncommitted"));
        assert!(blame_age_intensity(1_000, 1_000) > blame_age_intensity(1_000, 1_000 + 400 * 86_400));
    }
}
