// @author kongweiguang
#![deny(unsafe_code)]

//! Generation-fenced Explorer drag-and-drop with 4px threshold, 600ms auto-expand, edge scroll,
//! `Ctrl`/`Alt` copy mode, and `selection_roots()` deduplication.

use std::path::Path;
use std::time::{Duration, Instant};

use kode_core::workspace::{FileOpLifecycle, MoveOutcome};

use super::selection_roots::{is_same_or_descendant, next_copy_destination, selection_roots};
use super::{ExplorerOpError, PathRewrite, normalize_non_root_rel};

/// Minimum logical pointer travel before a press arms a file drag (`ref/winc` `tree_drag.rs`).
pub(crate) const DRAG_THRESHOLD_PX: f32 = 4.0;

/// Hover dwell on a collapsed folder before auto-expanding it during a drag.
pub(crate) const EXPLORER_DRAG_EXPAND_DELAY: Duration = Duration::from_millis(600);

/// Top/bottom viewport band height that triggers automatic tree scrolling while dragging.
pub(crate) const EDGE_SCROLL_BAND_PX: f32 = 24.0;

/// Maximum logical pixels per tick scrolled when the pointer touches a viewport edge.
pub(crate) const EDGE_SCROLL_SPEED_PX: f32 = 12.0;

/// One validated `(source -> destination)` move or copy entry within a drag-drop batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlannedDragMove {
    pub(crate) source: String,
    pub(crate) destination: String,
}

/// Specific reason a drag-and-drop hover or drop request was rejected before touching disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DropRejectReason {
    NoActiveDrag,
    StaleWorkspaceGeneration { expected: u64, actual: u64 },
    InvalidDestination(String),
    RootProtected,
    CycleIntoSelfOrDescendant { source: String, destination: String },
    SameParentNoOp { source: String },
    Collision { destination: String },
}

/// Result of preflight-checking a candidate drop target directory against active dragged paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DropValidation {
    Valid {
        destination_dir: String,
        moves: Vec<PlannedDragMove>,
    },
    Reject(DropRejectReason),
}

/// Summary returned after committing a validated Explorer drag-and-drop move or copy batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DragDropOutcome {
    pub(crate) rewrites: Vec<PathRewrite>,
    pub(crate) copied: Vec<String>,
    pub(crate) warnings: Vec<String>,
}

/// Timer-driven actions produced by `ExplorerDragState::poll_drag_tick`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DragTickOutcome {
    pub(crate) auto_expand_dir: Option<String>,
    pub(crate) scroll_delta_rows: i32,
    pub(crate) next_wake: Option<Duration>,
}

/// Transient Explorer drag-and-drop state isolated from committed tree state until drop commit.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ExplorerDragState {
    sources: Vec<String>,
    hover_dir: Option<String>,
    workspace_gen: u64,
    origin: Option<(f32, f32)>,
    armed: bool,
    copy_mode: bool,
    resting: Option<(String, Instant)>,
}

impl ExplorerDragState {
    /// Creates an idle drag state with no active dragged entries.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns whether a drag session exists (pending threshold or already armed).
    #[must_use]
    pub(crate) fn is_active(&self) -> bool {
        !self.sources.is_empty()
    }

    /// Returns whether pointer movement has crossed `DRAG_THRESHOLD_PX` and armed the drag.
    #[must_use]
    pub(crate) const fn is_armed(&self) -> bool {
        self.armed && !self.sources.is_empty()
    }

    /// Returns whether the active drag will copy (`Ctrl`/`Alt` held) instead of move.
    #[must_use]
    pub(crate) const fn is_copy_mode(&self) -> bool {
        self.copy_mode
    }

    /// Returns the normalized root dragged source paths for the active session.
    #[must_use]
    pub(crate) fn sources(&self) -> &[String] {
        &self.sources
    }

    /// Returns the currently hovered destination directory, if any.
    #[must_use]
    pub(crate) fn hover_dir(&self) -> Option<&str> {
        self.hover_dir.as_deref()
    }

    /// Starts an already-armed drag session (deduplicating descendants via `selection_roots`).
    pub(crate) fn begin_drag(
        &mut self,
        sources: Vec<String>,
        workspace_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.init_drag(sources, workspace_gen, None)
    }

    /// Starts a pointer-threshold drag session that arms only after moving `>= 4.0 px`.
    pub(crate) fn begin_drag_pending(
        &mut self,
        sources: Vec<String>,
        origin: (f32, f32),
        copy_mode: bool,
        workspace_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        self.init_drag(sources, workspace_gen, Some((origin, copy_mode)))
    }

    /// Shared initializer enforcing non-root normalization and `selection_roots` stripping.
    fn init_drag(
        &mut self,
        sources: Vec<String>,
        workspace_gen: u64,
        pending: Option<((f32, f32), bool)>,
    ) -> Result<(), ExplorerOpError> {
        let mut normalized = Vec::with_capacity(sources.len());
        for raw in sources {
            normalized.push(normalize_non_root_rel(&raw)?);
        }
        let roots = selection_roots(&normalized);
        if roots.is_empty() {
            return Err(ExplorerOpError::RootProtected);
        }
        let (origin, armed, copy_mode) = match pending {
            Some((pt, copy)) => (Some(pt), false, copy),
            None => (None, true, false),
        };
        self.sources = roots;
        self.hover_dir = None;
        self.workspace_gen = workspace_gen;
        self.origin = origin;
        self.armed = armed;
        self.copy_mode = copy_mode;
        self.resting = None;
        Ok(())
    }

    /// Updates pointer coordinates, arming the drag once distance reaches `DRAG_THRESHOLD_PX`.
    pub(crate) fn update_pointer(&mut self, x: f32, y: f32, copy_mode: bool) -> bool {
        if !self.is_active() {
            return false;
        }
        self.copy_mode = copy_mode;
        if !self.armed {
            let Some((ox, oy)) = self.origin else {
                self.armed = true;
                return true;
            };
            if (x - ox).hypot(y - oy) < DRAG_THRESHOLD_PX {
                return false;
            }
            self.armed = true;
        }
        true
    }

    /// Updates whether the active drag copies instead of moves (`Ctrl`/`Alt` toggle).
    pub(crate) fn set_copy_mode(&mut self, copy_mode: bool) {
        if self.is_active() {
            self.copy_mode = copy_mode;
        }
    }

    /// Updates the hovered drop target directory without mutating the filesystem.
    pub(crate) fn update_hover(&mut self, target_dir: Option<String>) {
        if self.is_active() {
            self.hover_dir = target_dir.map(|dir| normalize_dir_rel(&dir));
            self.resting = None;
        }
    }

    /// Updates hover target and tracks collapsed-folder dwell timer for 600ms auto-expand.
    pub(crate) fn update_hover_timed(
        &mut self,
        target_dir: Option<String>,
        is_collapsed_dir: bool,
        now: Instant,
    ) {
        if !self.is_active() {
            return;
        }
        let next = target_dir.map(|dir| normalize_dir_rel(&dir));
        self.hover_dir.clone_from(&next);
        if is_collapsed_dir
            && let Some(dir) = next
            && !dir.is_empty()
        {
            let same = self.resting.as_ref().is_some_and(|(existing, _)| existing == &dir);
            if !same {
                self.resting = Some((dir, now));
            }
        } else {
            self.resting = None;
        }
    }

    /// Evaluates auto-expand dwell (`600ms`) and edge auto-scroll bands while dragging.
    pub(crate) fn poll_drag_tick(
        &mut self,
        now: Instant,
        pointer_y: f32,
        tree_top_y: f32,
        tree_bottom_y: f32,
    ) -> DragTickOutcome {
        let mut out = DragTickOutcome::default();
        if !self.is_armed() {
            return out;
        }
        if let Some((dir, since)) = self.resting.clone() {
            let due = since + EXPLORER_DRAG_EXPAND_DELAY;
            if now >= due {
                out.auto_expand_dir = Some(dir);
                self.resting = None;
            } else {
                out.next_wake = Some(due.saturating_duration_since(now));
            }
        }
        if tree_bottom_y > tree_top_y {
            let push = if pointer_y < tree_top_y + EDGE_SCROLL_BAND_PX {
                pointer_y - (tree_top_y + EDGE_SCROLL_BAND_PX)
            } else if pointer_y > tree_bottom_y - EDGE_SCROLL_BAND_PX {
                pointer_y - (tree_bottom_y - EDGE_SCROLL_BAND_PX)
            } else {
                0.0
            };
            if push.abs() > 0.0 {
                let raw = (push / EDGE_SCROLL_BAND_PX) * EDGE_SCROLL_SPEED_PX;
                let rows = if raw < 0.0 {
                    (-((-raw) / EDGE_SCROLL_SPEED_PX).ceil()) as i32
                } else {
                    (raw / EDGE_SCROLL_SPEED_PX).ceil() as i32
                };
                out.scroll_delta_rows = rows.clamp(-3, 3);
                let frame = Duration::from_millis(16);
                out.next_wake = Some(out.next_wake.map_or(frame, |w| w.min(frame)));
            }
        }
        out
    }

    /// Cancels any active drag session and clears hover, origin, copy mode, and timers.
    pub(crate) fn cancel_drag(&mut self) {
        self.sources.clear();
        self.hover_dir = None;
        self.origin = None;
        self.armed = false;
        self.copy_mode = false;
        self.resting = None;
    }

    /// Clears stale drag state whenever the workbench switches workspace root or generation.
    pub(crate) fn switch_workspace(&mut self, new_gen: u64) {
        self.cancel_drag();
        self.workspace_gen = new_gen;
    }

    /// Runs full preflight validation (generation fence, cycle guard, no-op, collisions).
    #[must_use]
    pub(crate) fn validate_drop_target(
        &self,
        file_ops: &FileOpLifecycle,
        target_dir: &str,
        expected_gen: u64,
    ) -> DropValidation {
        self.validate_drop_target_mode(file_ops, target_dir, expected_gen, self.copy_mode)
    }

    /// Preflights a candidate drop in either Move or Copy mode.
    #[must_use]
    pub(crate) fn validate_drop_target_mode(
        &self,
        file_ops: &FileOpLifecycle,
        target_dir: &str,
        expected_gen: u64,
        copy_mode: bool,
    ) -> DropValidation {
        if !self.is_active() {
            return DropValidation::Reject(DropRejectReason::NoActiveDrag);
        }
        if self.workspace_gen != expected_gen {
            return DropValidation::Reject(DropRejectReason::StaleWorkspaceGeneration {
                expected: self.workspace_gen,
                actual: expected_gen,
            });
        }
        let clean_dest = normalize_dir_rel(target_dir);
        if clean_dest.split('/').any(|seg| seg == "..") {
            return DropValidation::Reject(DropRejectReason::InvalidDestination(clean_dest));
        }
        let mut moves = Vec::with_capacity(self.sources.len());
        for source in &self.sources {
            if source.is_empty() {
                return DropValidation::Reject(DropRejectReason::RootProtected);
            }
            let Some(file_name) = source.rsplit('/').next().filter(|name| !name.is_empty()) else {
                return DropValidation::Reject(DropRejectReason::InvalidDestination(source.clone()));
            };
            if is_same_or_descendant(source, &clean_dest) {
                let destination = if clean_dest.is_empty() {
                    file_name.to_owned()
                } else {
                    format!("{clean_dest}/{file_name}")
                };
                return DropValidation::Reject(DropRejectReason::CycleIntoSelfOrDescendant {
                    source: source.clone(),
                    destination,
                });
            }
            let destination = if copy_mode {
                next_copy_destination(file_ops.root(), &clean_dest, file_name)
            } else {
                if parent_dir(source) == clean_dest {
                    return DropValidation::Reject(DropRejectReason::SameParentNoOp {
                        source: source.clone(),
                    });
                }
                let direct = if clean_dest.is_empty() {
                    file_name.to_owned()
                } else {
                    format!("{clean_dest}/{file_name}")
                };
                if std::fs::symlink_metadata(file_ops.root().join(&direct)).is_ok() {
                    return DropValidation::Reject(DropRejectReason::Collision {
                        destination: direct,
                    });
                }
                direct
            };
            moves.push(PlannedDragMove {
                source: source.clone(),
                destination,
            });
        }
        DropValidation::Valid {
            destination_dir: clean_dest,
            moves,
        }
    }

    /// Commits a validated drag batch in the state's active move or copy mode.
    pub(crate) fn commit_drop(
        &mut self,
        file_ops: &FileOpLifecycle,
        target_dir: &str,
        expected_gen: u64,
    ) -> Result<DragDropOutcome, DropRejectReason> {
        let copy_mode = self.copy_mode;
        self.commit_drop_with_mode(file_ops, target_dir, expected_gen, copy_mode)
    }

    /// Commits a validated drag batch using explicit `copy_mode` (with rollback on move failure).
    pub(crate) fn commit_drop_with_mode(
        &mut self,
        file_ops: &FileOpLifecycle,
        target_dir: &str,
        expected_gen: u64,
        copy_mode: bool,
    ) -> Result<DragDropOutcome, DropRejectReason> {
        let moves = match self.validate_drop_target_mode(file_ops, target_dir, expected_gen, copy_mode) {
            DropValidation::Valid { moves, .. } => moves,
            DropValidation::Reject(reason) => {
                self.cancel_drag();
                return Err(reason);
            }
        };
        self.cancel_drag();
        if copy_mode {
            return commit_copy_batch(file_ops, moves);
        }
        commit_move_batch(file_ops, moves)
    }
}

/// Copies every planned entry without mutating originals, auto-suffixing collisions.
fn commit_copy_batch(
    file_ops: &FileOpLifecycle,
    moves: Vec<PlannedDragMove>,
) -> Result<DragDropOutcome, DropRejectReason> {
    let mut outcome = DragDropOutcome::default();
    for planned in moves {
        if let Err(error) = file_ops.copy(Path::new(&planned.source), Path::new(&planned.destination)) {
            return Err(DropRejectReason::InvalidDestination(format!(
                "copy failed for '{}': {error}",
                planned.source
            )));
        }
        outcome.copied.push(planned.destination);
    }
    Ok(outcome)
}

/// Moves every planned entry with best-effort reverse rollback on partial failure.
fn commit_move_batch(
    file_ops: &FileOpLifecycle,
    moves: Vec<PlannedDragMove>,
) -> Result<DragDropOutcome, DropRejectReason> {
    let mut outcome = DragDropOutcome::default();
    let mut completed: Vec<(String, String)> = Vec::with_capacity(moves.len());
    for planned in moves {
        match file_ops.move_path(Path::new(&planned.source), Path::new(&planned.destination)) {
            Ok(MoveOutcome::PartialSourceRetained(retention)) => {
                outcome.warnings.push(format!(
                    "moved '{}' to '{}', retained source at '{}'",
                    planned.source,
                    planned.destination,
                    retention.retained_source_path().display()
                ));
                completed.push((planned.source.clone(), planned.destination.clone()));
                outcome.rewrites.push(PathRewrite {
                    old_path: planned.source,
                    new_path: planned.destination,
                });
            }
            Ok(_) => {
                completed.push((planned.source.clone(), planned.destination.clone()));
                outcome.rewrites.push(PathRewrite {
                    old_path: planned.source,
                    new_path: planned.destination,
                });
            }
            Err(error) => {
                for (src, dst) in completed.into_iter().rev() {
                    let _ = file_ops.move_path(Path::new(&dst), Path::new(&src));
                }
                return Err(DropRejectReason::InvalidDestination(format!(
                    "move failed and prior entries were rolled back: {error}"
                )));
            }
        }
    }
    Ok(outcome)
}

/// Normalizes a relative directory path, mapping empty/`"."` to workspace root `""`.
fn normalize_dir_rel(raw: &str) -> String {
    let normalized = raw.trim().replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() || trimmed == "." {
        String::new()
    } else {
        trimmed.to_owned()
    }
}

/// Returns the parent directory prefix of a normalized non-root relative path.
fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

#[cfg(test)]
#[path = "drag_drop_tests.rs"]
mod tests;
