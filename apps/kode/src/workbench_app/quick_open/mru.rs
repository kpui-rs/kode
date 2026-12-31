// @author kongweiguang
#![deny(unsafe_code)]

//! Bounded MRU tracking for Quick Open recent files (`QO-05`) and Command Palette (`CP-04`).

use std::cmp::Reverse;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kpui::kit::mru_list::MruCycleTracker;

use super::commands_catalog::{filter_commands, preset_shortcut_for_command};
use super::plugin_commands::{PluginCommandEntry, build_plugin_command_items};
use super::{QuickOpenItem, QuickOpenItemKind};
use crate::workbench_app::picker::KeymapPreset;

/// Maximum retained MRU entries for files and commands inside Quick Open.
pub(crate) const MAX_QUICK_OPEN_MRU: usize = 32;
/// Hard ceiling on persisted command MRU file bytes read at startup.
const MAX_COMMAND_MRU_BYTES: u64 = 16 * 1024;
/// File name under the user data directory holding persisted Command Palette MRU IDs.
const COMMAND_MRU_FILE_NAME: &str = "command_palette_mru.txt";

/// Resolves the per-user Command Palette MRU persistence file via the canonical user-data-dir
/// resolver (`--user-data-dir` -> `KODE_HOME` -> OS default) so isolated profiles never share MRU.
#[cfg(not(test))]
fn default_command_mru_path() -> Option<PathBuf> {
    kode_core::workbench::resolve_user_data_dir().map(|dir| dir.join(COMMAND_MRU_FILE_NAME))
}

#[cfg(test)]
fn command_mru_path_for<F>(
    profile: kode_core::workbench::TargetOsProfile,
    environment: F,
) -> Option<PathBuf>
where
    F: FnMut(&str) -> Option<std::ffi::OsString>,
{
    kode_core::workbench::resolve_user_data_dir_for(profile, environment)
        .ok()
        .map(|dir| dir.join(COMMAND_MRU_FILE_NAME))
}

/// Tracks most-recently-opened file paths and most-recently-executed command IDs.
///
/// Delegates bounded MRU promotion, deduplication, and ordering state to
/// `kpui::kit::mru_list::MruCycleTracker` rather than maintaining a parallel list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuickOpenMru {
    files: MruCycleTracker<String>,
    commands: MruCycleTracker<String>,
    commands_path: Option<PathBuf>,
}

impl Default for QuickOpenMru {
    fn default() -> Self {
        #[cfg(not(test))]
        {
            if let Some(path) = default_command_mru_path() {
                return Self::with_commands_path(path);
            }
        }
        Self {
            files: MruCycleTracker::new(MAX_QUICK_OPEN_MRU),
            commands: MruCycleTracker::new(MAX_QUICK_OPEN_MRU),
            commands_path: None,
        }
    }
}

impl QuickOpenMru {
    /// Creates an MRU tracker backed by `path`, loading any persisted command history immediately.
    #[must_use]
    pub(crate) fn with_commands_path(path: PathBuf) -> Self {
        let mut mru = Self {
            files: MruCycleTracker::new(MAX_QUICK_OPEN_MRU),
            commands: MruCycleTracker::new(MAX_QUICK_OPEN_MRU),
            commands_path: Some(path),
        };
        if let Some(p) = mru.commands_path.clone() {
            mru.load_commands_from_path(&p);
        }
        mru
    }
    /// Promotes `path` to the front of recent files (normalized with `/` separators).
    pub(crate) fn record_file(&mut self, path: &str) {
        let normalized = path.replace('\\', "/");
        if normalized.is_empty() {
            return;
        }
        self.files.touch(normalized);
    }

    /// Removes `path` from the tracked recent-files list (used by `Delete` in Recent Files).
    pub(crate) fn remove_file(&mut self, path: &str) {
        let normalized = kode_core::strip_verbatim_prefix(path).replace('\\', "/");
        if !normalized.is_empty() {
            self.files.remove(&normalized);
        }
    }

    /// Returns tracked recent file paths ordered from most-recently-visited to oldest.
    #[must_use]
    pub(crate) fn ordered_files(&self) -> &[String] {
        self.files.ordered()
    }

    /// Promotes `id` to the front of recent commands and persists when a backing path is wired.
    pub(crate) fn record_command(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        self.commands.touch(id.to_owned());
        if let Some(path) = self.commands_path.as_deref() {
            let _ = self.save_commands_to_path(path);
        }
    }

    /// Returns tracked recent command IDs ordered from most-recently-executed to oldest.
    #[must_use]
    pub(crate) fn ordered_commands(&self) -> &[String] {
        self.commands.ordered()
    }

    /// Restores newest-first command MRU entries cleanly up to `MAX_QUICK_OPEN_MRU`.
    pub(crate) fn restore_commands(&mut self, ids: &[String]) {
        self.commands = MruCycleTracker::new(MAX_QUICK_OPEN_MRU);
        for id in ids.iter().take(MAX_QUICK_OPEN_MRU).rev() {
            let trimmed = id.trim();
            if !trimmed.is_empty() {
                self.commands.touch(trimmed.to_owned());
            }
        }
    }

    /// Atomically persists recent command IDs (newest-first, bounded to `MAX_QUICK_OPEN_MRU`).
    pub(crate) fn save_commands_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("create mru dir failed: {e}"))?;
        }
        let body = self.ordered_commands().join("\n");
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let tmp_name = format!(".kode-cmd-mru-{}-{nanos}.tmp", std::process::id());
        let tmp_path = path
            .parent()
            .map_or_else(|| Path::new(&tmp_name).to_path_buf(), |p| p.join(&tmp_name));
        let write_res = (|| -> Result<(), String> {
            let mut file =
                fs::File::create(&tmp_path).map_err(|e| format!("create mru temp failed: {e}"))?;
            file.write_all(body.as_bytes())
                .map_err(|e| format!("write mru temp failed: {e}"))?;
            file.sync_all()
                .map_err(|e| format!("sync mru temp failed: {e}"))?;
            drop(file);
            fs::rename(&tmp_path, path).map_err(|e| format!("rename mru temp failed: {e}"))?;
            Ok(())
        })();
        if write_res.is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
        write_res
    }

    /// Loads persisted command IDs cleanly, degrading to empty state on missing or corrupt files.
    pub(crate) fn load_commands_from_path(&mut self, path: &Path) {
        let Ok(meta) = fs::metadata(path) else {
            return;
        };
        if !meta.is_file() || meta.len() > MAX_COMMAND_MRU_BYTES {
            return;
        }
        let Ok(raw) = fs::read_to_string(path) else {
            return;
        };
        let ids: Vec<String> = raw
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        self.restore_commands(&ids);
    }

    /// Builds Command Palette items ranked before truncation so MRU entries always surface.
    ///
    /// Empty queries bubble recently executed commands to the top with a localized hint badge;
    /// non-empty queries rank by fuzzy score first and break equal-score ties by MRU recency.
    #[must_use]
    pub(crate) fn build_ranked_command_items(
        &self,
        inner: &str,
        limit: usize,
        preset: KeymapPreset,
        overrides: &[(String, String)],
        plugin_commands: &[PluginCommandEntry],
    ) -> Vec<QuickOpenItem> {
        if limit == 0 {
            return Vec::new();
        }
        let empty_query = inner.trim().is_empty();
        let mut ranked: Vec<(i32, usize, usize, QuickOpenItem)> = Vec::new();
        let mut seq = 0_usize;
        for m in filter_commands(inner, usize::MAX) {
            let badge = overrides
                .iter()
                .find(|(id, _)| id == m.command.id)
                .map(|(_, chord)| chord.clone())
                .unwrap_or_else(|| preset_shortcut_for_command(preset, m.command.id));
            let rank = self.command_rank(m.command.id);
            let item = QuickOpenItem {
                title: m.title,
                subtitle: m.category,
                badge,
                icon: crate::icons::KodeIcon::Keyboard.source(),
                match_positions: m.match_positions,
                kind: QuickOpenItemKind::Command {
                    id: m.command.id,
                    action: m.command.action,
                },
            };
            ranked.push((m.score, rank, seq, item));
            seq += 1;
        }
        for (score, item) in build_plugin_command_items(plugin_commands, inner, usize::MAX) {
            let rank = match &item.kind {
                QuickOpenItemKind::PluginCommand { command_id, .. } => self.command_rank(command_id),
                _ => usize::MAX,
            };
            ranked.push((score, rank, seq, item));
            seq += 1;
        }
        if empty_query {
            ranked.sort_by_key(|(_, rank, order, _)| (*rank, *order));
        } else {
            ranked.sort_by_key(|(score, rank, order, _)| (Reverse(*score), *rank, *order));
        }
        ranked.truncate(limit);
        let recent_label = empty_query
            .then(|| crate::workbench_app::i18n::tr("cmd-qo-recently-used"));
        ranked
            .into_iter()
            .map(|(_, rank, _, mut item)| {
                if rank != usize::MAX
                    && let Some(label) = recent_label.as_deref()
                {
                    item.badge = if item.badge.is_empty() {
                        label.to_owned()
                    } else {
                        format!("{label} · {}", item.badge)
                    };
                }
                item
            })
            .collect()
    }

    /// Returns a stable priority rank for a file path (`0` = newest MRU, `usize::MAX` = not recent).
    #[must_use]
    pub(crate) fn file_rank(&self, path: &str) -> usize {
        let normalized = path.replace('\\', "/");
        self.files
            .ordered()
            .iter()
            .position(|entry| entry == &normalized)
            .unwrap_or(usize::MAX)
    }

    /// Returns a stable priority rank for a command ID (`0` = newest MRU, `usize::MAX` = not recent).
    #[must_use]
    pub(crate) fn command_rank(&self, id: &str) -> usize {
        self.commands
            .ordered()
            .iter()
            .position(|entry| entry == id)
            .unwrap_or(usize::MAX)
    }

    /// Reorders `items` stably so recent files appear ahead of unvisited files.
    pub(crate) fn sort_file_items(&self, items: &mut [QuickOpenItem]) {
        if self.files.ordered().is_empty() {
            return;
        }
        items.sort_by_key(|item| match &item.kind {
            QuickOpenItemKind::File { path } => self.file_rank(path),
            _ => usize::MAX,
        });
    }

    /// Reorders `items` stably so recently executed commands appear ahead of others.
    #[cfg(test)]
    pub(crate) fn sort_command_items(&self, items: &mut [QuickOpenItem]) {
        if self.commands.ordered().is_empty() {
            return;
        }
        items.sort_by_key(|item| match &item.kind {
            QuickOpenItemKind::Command { id, .. } => self.command_rank(id),
            QuickOpenItemKind::PluginCommand { command_id, .. } => self.command_rank(command_id),
            _ => usize::MAX,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::KodeIcon;
    use crate::workbench_app::quick_open::QuickOpenAction;

    fn file_item(path: &str) -> QuickOpenItem {
        QuickOpenItem {
            title: path.to_owned(),
            subtitle: String::new(),
            badge: String::new(),
            icon: KodeIcon::File.source(),
            match_positions: Vec::new(),
            kind: QuickOpenItemKind::File { path: path.to_owned() },
        }
    }

    fn cmd_item(id: &'static str) -> QuickOpenItem {
        QuickOpenItem {
            title: id.to_owned(),
            subtitle: String::new(),
            badge: String::new(),
            icon: KodeIcon::Keyboard.source(),
            match_positions: Vec::new(),
            kind: QuickOpenItemKind::Command {
                id,
                action: QuickOpenAction::SetThemeDark,
            },
        }
    }

    #[test]
    fn mru_orders_recent_files_and_commands_stably_and_normalizes_slashes() {
        let mut mru = QuickOpenMru::default();
        mru.record_file("src\\main.rs");
        mru.record_file("src/lib.rs");
        let mut files = vec![file_item("a.rs"), file_item("src/main.rs"), file_item("src/lib.rs"), file_item("b.rs")];
        mru.sort_file_items(&mut files);
        let ordered: Vec<&str> = files.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(ordered, vec!["src/lib.rs", "src/main.rs", "a.rs", "b.rs"]);

        mru.record_command("kode.settings");
        mru.record_command("kode.search");
        let mut cmds = vec![cmd_item("kode.a"), cmd_item("kode.settings"), cmd_item("kode.search")];
        mru.sort_command_items(&mut cmds);
        let ordered_cmds: Vec<&str> = cmds.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(ordered_cmds, vec!["kode.search", "kode.settings", "kode.a"]);
    }

    #[test]
    fn command_mru_bubbles_tail_command_with_badge_breaks_ties_and_persists() {
        let mut mru = QuickOpenMru::default();
        // Record a command located past MAX_QUERY_RESULTS in COMMAND_DEFS.
        mru.record_command("dev.toggle_perf_hud");
        mru.record_command("git.toggle_blame");

        let empty_items = mru.build_ranked_command_items(
            "",
            10,
            KeymapPreset::IntelliJIdea,
            &[],
            &[],
        );
        let top_ids: Vec<&str> = empty_items
            .iter()
            .filter_map(|i| match &i.kind {
                QuickOpenItemKind::Command { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(top_ids[0], "git.toggle_blame");
        assert_eq!(top_ids[1], "dev.toggle_perf_hud");
        let recent_label = crate::workbench_app::i18n::tr("cmd-qo-recently-used");
        assert!(empty_items[0].badge.contains(&recent_label));
        assert!(empty_items[1].badge.contains(&recent_label));
        assert!(!empty_items[2].badge.contains(&recent_label));

        // Bounded cap at MAX_QUICK_OPEN_MRU (32) with newest-first deduplication.
        let mut capped = QuickOpenMru::default();
        for idx in 0..(MAX_QUICK_OPEN_MRU + 10) {
            capped.record_command(&format!("cmd.{idx}"));
        }
        capped.record_command("cmd.41");
        assert_eq!(capped.ordered_commands().len(), MAX_QUICK_OPEN_MRU);
        assert_eq!(capped.ordered_commands()[0], "cmd.41");
        assert_eq!(capped.ordered_commands()[1], "cmd.40");

        // Atomic persistence round-trip and corrupt/missing fallback.
        let path = std::env::temp_dir().join(format!(
            "kode-w57-cmd-mru-{}.txt",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        capped
            .save_commands_to_path(&path)
            .unwrap_or_else(|e| panic!("save failed: {e}"));
        let mut restored = QuickOpenMru::default();
        restored.load_commands_from_path(&path);
        assert_eq!(restored.ordered_commands(), capped.ordered_commands());
        let _ = fs::remove_file(&path);

        // Missing file leaves state untouched.
        let mut missing = QuickOpenMru::default();
        missing.load_commands_from_path(&path);
        assert!(missing.ordered_commands().is_empty());

        // Real startup + record_command auto-persistence restart path.
        let live_path = std::env::temp_dir().join(format!(
            "kode-w57-cmd-mru-live-{}.txt",
            std::process::id()
        ));
        let _ = fs::remove_file(&live_path);
        let mut session1 = QuickOpenMru::with_commands_path(live_path.clone());
        session1.record_command("git.toggle_blame");
        session1.record_command("dev.toggle_perf_hud");
        let session2 = QuickOpenMru::with_commands_path(live_path.clone());
        assert_eq!(
            session2.ordered_commands(),
            &["dev.toggle_perf_hud".to_owned(), "git.toggle_blame".to_owned()]
        );
        let _ = fs::remove_file(&live_path);
    }

    #[test]
    fn command_mru_path_respects_kode_home_and_falls_back_to_os_user_data_dir() {
        use kode_core::workbench::TargetOsProfile;
        use std::ffi::OsString;

        let env_with = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| OsString::from(v))
            }
        };

        let isolated = command_mru_path_for(
            TargetOsProfile::Windows,
            env_with(&[
                ("KODE_HOME", r"C:\isolated\profile-a"),
                ("LOCALAPPDATA", r"C:\Users\real\AppData\Local"),
                ("APPDATA", r"C:\Users\real\AppData\Roaming"),
            ]),
        );
        assert_eq!(
            isolated,
            Some(PathBuf::from(r"C:\isolated\profile-a").join(COMMAND_MRU_FILE_NAME))
        );

        let fallback = command_mru_path_for(
            TargetOsProfile::Windows,
            env_with(&[("APPDATA", r"C:\Users\real\AppData\Roaming")]),
        );
        assert_eq!(
            fallback,
            Some(
                PathBuf::from(r"C:\Users\real\AppData\Roaming")
                    .join("kode")
                    .join(COMMAND_MRU_FILE_NAME)
            )
        );
    }
}
