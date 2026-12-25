// @author kongweiguang
#![deny(unsafe_code)]
#![allow(
    dead_code,
    reason = "Phase 5b Explorer drag-and-drop state machine wired into workbench_app after Phase 4/5a exit."
)]

//! Generation-fenced Explorer drag-and-drop move state machine with cycle guard and rollback.

use std::path::Path;

use kode_core::workspace::{FileOpLifecycle, MoveOutcome};

use super::{ExplorerOpError, PathRewrite, normalize_non_root_rel};

/// One validated `(source -> destination)` move entry within an atomic drag-drop batch.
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

/// Summary returned after committing a validated Explorer drag-and-drop move batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DragDropOutcome {
    pub(crate) rewrites: Vec<PathRewrite>,
    pub(crate) warnings: Vec<String>,
}

/// Transient Explorer drag-and-drop state isolated from committed tree state until drop commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExplorerDragState {
    sources: Vec<String>,
    hover_dir: Option<String>,
    workspace_gen: u64,
}

impl ExplorerDragState {
    /// Creates an idle drag state with no active dragged entries.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Returns whether a drag session is currently active.
    #[must_use]
    pub(crate) fn is_active(&self) -> bool {
        !self.sources.is_empty()
    }

    /// Returns the normalized dragged source paths for the active session.
    #[must_use]
    pub(crate) fn sources(&self) -> &[String] {
        &self.sources
    }

    /// Returns the currently hovered destination directory, if any.
    #[must_use]
    pub(crate) fn hover_dir(&self) -> Option<&str> {
        self.hover_dir.as_deref()
    }

    /// Starts a new drag session bound to `workspace_gen`, deduplicating normalized paths.
    pub(crate) fn begin_drag(
        &mut self,
        sources: Vec<String>,
        workspace_gen: u64,
    ) -> Result<(), ExplorerOpError> {
        let mut clean = Vec::new();
        for raw in sources {
            let normalized = normalize_non_root_rel(&raw)?;
            if !clean.iter().any(|existing| existing == &normalized) {
                clean.push(normalized);
            }
        }
        if clean.is_empty() {
            return Err(ExplorerOpError::RootProtected);
        }
        self.sources = clean;
        self.hover_dir = None;
        self.workspace_gen = workspace_gen;
        Ok(())
    }

    /// Updates the hovered drop target directory without mutating the filesystem.
    pub(crate) fn update_hover(&mut self, target_dir: Option<String>) {
        if self.is_active() {
            self.hover_dir = target_dir.map(|dir| normalize_dir_rel(&dir));
        }
    }

    /// Cancels any active drag session and clears hover feedback cleanly.
    pub(crate) fn cancel_drag(&mut self) {
        self.sources.clear();
        self.hover_dir = None;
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
            let destination = if clean_dest.is_empty() {
                file_name.to_owned()
            } else {
                format!("{clean_dest}/{file_name}")
            };
            if is_same_or_descendant(source, &clean_dest) {
                return DropValidation::Reject(DropRejectReason::CycleIntoSelfOrDescendant {
                    source: source.clone(),
                    destination,
                });
            }
            if parent_dir(source) == clean_dest {
                return DropValidation::Reject(DropRejectReason::SameParentNoOp {
                    source: source.clone(),
                });
            }
            if std::fs::symlink_metadata(file_ops.root().join(&destination)).is_ok() {
                return DropValidation::Reject(DropRejectReason::Collision { destination });
            }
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

    /// Commits a validated drag batch via `FileOpLifecycle::move_path` with best-effort rollback.
    pub(crate) fn commit_drop(
        &mut self,
        file_ops: &FileOpLifecycle,
        target_dir: &str,
        expected_gen: u64,
    ) -> Result<DragDropOutcome, DropRejectReason> {
        let validation = self.validate_drop_target(file_ops, target_dir, expected_gen);
        let DropValidation::Valid { moves, .. } = validation else {
            self.cancel_drag();
            return match validation {
                DropValidation::Reject(reason) => Err(reason),
                DropValidation::Valid { .. } => unreachable!(),
            };
        };
        self.cancel_drag();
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
                    // Best-effort reverse rollback so partial batch moves leave the tree clean.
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

/// Detects moving a directory onto itself or inside any descendant (case-folded on Windows).
fn is_same_or_descendant(source: &str, dest_dir: &str) -> bool {
    if dest_dir.is_empty() {
        return false;
    }
    #[cfg(windows)]
    let (src_cmp, dst_cmp) = (source.to_ascii_lowercase(), dest_dir.to_ascii_lowercase());
    #[cfg(not(windows))]
    let (src_cmp, dst_cmp) = (source.to_owned(), dest_dir.to_owned());
    dst_cmp == src_cmp
        || dst_cmp
            .strip_prefix(src_cmp.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let root = std::env::temp_dir().join(format!(
                "kode-feat4-dnd-{tag}-{}-{nanos}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            let _ = fs::create_dir_all(&root);
            Self(root)
        }

        fn lifecycle(&self) -> FileOpLifecycle {
            FileOpLifecycle::new(self.0.clone())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn drag_drop_moves_file_and_folder_emitting_path_rewrites() {
        let scratch = Scratch::new("move");
        let _ = fs::create_dir_all(scratch.0.join("src/sub"));
        let _ = fs::create_dir_all(scratch.0.join("dst"));
        let _ = fs::write(scratch.0.join("src/a.rs"), "a");
        let _ = fs::write(scratch.0.join("src/sub/b.rs"), "b");

        let ops = scratch.lifecycle();
        let mut drag = ExplorerDragState::new();
        assert!(drag.begin_drag(vec!["src/a.rs".to_owned(), "src/sub".to_owned()], 7).is_ok());
        drag.update_hover(Some("dst".to_owned()));
        assert_eq!(drag.hover_dir(), Some("dst"));
        let outcome = drag
            .commit_drop(&ops, "dst", 7)
            .unwrap_or_else(|e| panic!("drop failed: {e:?}"));
        assert!(!drag.is_active());
        assert_eq!(
            outcome.rewrites,
            vec![
                PathRewrite {
                    old_path: "src/a.rs".to_owned(),
                    new_path: "dst/a.rs".to_owned(),
                },
                PathRewrite {
                    old_path: "src/sub".to_owned(),
                    new_path: "dst/sub".to_owned(),
                },
            ]
        );
        assert!(scratch.0.join("dst/a.rs").exists());
        assert!(scratch.0.join("dst/sub/b.rs").exists());
        assert!(!scratch.0.join("src/a.rs").exists());
    }

    #[test]
    fn cycle_guard_and_same_parent_noop_reject_without_touching_disk() {
        let scratch = Scratch::new("cycle");
        let _ = fs::create_dir_all(scratch.0.join("pkg/nested"));
        let _ = fs::write(scratch.0.join("pkg/lib.rs"), "lib");
        let ops = scratch.lifecycle();

        let mut drag = ExplorerDragState::new();
        assert!(drag.begin_drag(vec!["pkg".to_owned()], 1).is_ok());
        assert!(matches!(
            drag.validate_drop_target(&ops, "pkg", 1),
            DropValidation::Reject(DropRejectReason::CycleIntoSelfOrDescendant { .. })
        ));
        assert!(matches!(
            drag.validate_drop_target(&ops, "pkg\\nested", 1),
            DropValidation::Reject(DropRejectReason::CycleIntoSelfOrDescendant { .. })
        ));
        assert!(matches!(
            drag.validate_drop_target(&ops, "", 1),
            DropValidation::Reject(DropRejectReason::SameParentNoOp { .. })
        ));
        assert!(scratch.0.join("pkg/lib.rs").exists());
    }

    #[test]
    fn collision_preflight_rejects_whole_batch_and_stale_gen_cancels() {
        let scratch = Scratch::new("collision");
        let _ = fs::create_dir_all(scratch.0.join("src"));
        let _ = fs::create_dir_all(scratch.0.join("dst"));
        let _ = fs::write(scratch.0.join("src/first.rs"), "1");
        let _ = fs::write(scratch.0.join("src/second.rs"), "2");
        let _ = fs::write(scratch.0.join("dst/second.rs"), "existing");
        let ops = scratch.lifecycle();

        let mut drag = ExplorerDragState::new();
        assert!(drag.begin_drag(vec!["src/first.rs".to_owned(), "src/second.rs".to_owned()], 3).is_ok());
        assert!(matches!(
            drag.validate_drop_target(&ops, "dst", 3),
            DropValidation::Reject(DropRejectReason::Collision { .. })
        ));
        assert!(scratch.0.join("src/first.rs").exists(), "first item must stay untouched");
        assert!(!scratch.0.join("dst/first.rs").exists());

        assert!(matches!(
            drag.commit_drop(&ops, "dst", 4),
            Err(DropRejectReason::StaleWorkspaceGeneration { expected: 3, actual: 4 })
        ));
        assert!(!drag.is_active());
        assert!(scratch.0.join("src/first.rs").exists());
    }
}
