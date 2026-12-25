// @author kongweiguang
#![deny(unsafe_code)]

//! Rollback backup store saved under `<git_dir>/kode-discard-backups/` (FIFO capped at 20).

use std::io::Write;
use std::path::{Path, PathBuf};

/// Subdirectory inside per-worktree `git_dir` holding discard rollback backups.
pub const DISCARD_BACKUPS_DIR_NAME: &str = "kode-discard-backups";
/// Manifest file recording each backed-up relative path and original existence flag.
pub const BACKUP_MANIFEST_FILE: &str = "manifest.json";
/// Hard FIFO limit on retained rollback backup directories.
pub const MAX_DISCARD_BACKUPS: usize = 20;

/// Metadata for one file captured in a rollback backup snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscardBackupEntry {
    pub rel_path: String,
    pub existed: bool,
    pub byte_len: u64,
}

/// Complete manifest persisted inside one backup snapshot directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscardBackupManifest {
    pub id: String,
    pub created_ms: u64,
    pub entries: Vec<DiscardBackupEntry>,
}

/// Manages byte-exact rollback backups scoped strictly to one worktree's `git_dir`.
#[derive(Clone, Debug)]
pub struct DiscardBackupStore {
    root: PathBuf,
    next_seq: u64,
}

impl DiscardBackupStore {
    /// Targets `<git_dir>/kode-discard-backups/` (linked-worktree safe).
    #[must_use]
    pub fn new(git_dir: &Path) -> Self {
        Self {
            root: git_dir.join(DISCARD_BACKUPS_DIR_NAME),
            next_seq: 1,
        }
    }

    /// Returns the backup storage directory path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Backs up exact bytes for `rel_paths` and prunes the oldest directories past 20 entries.
    pub fn backup_files(
        &mut self,
        worktree_root: &Path,
        rel_paths: &[String],
        now_ms: u64,
    ) -> Result<DiscardBackupManifest, String> {
        std::fs::create_dir_all(&self.root)
            .map_err(|e| format!("create discard backup root failed: {e}"))?;
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let id = format!("{now_ms:013}-{seq:06}");
        let snap_dir = self.root.join(&id);
        let files_dir = snap_dir.join("files");
        std::fs::create_dir_all(&files_dir)
            .map_err(|e| format!("create discard backup dir failed: {e}"))?;

        let mut entries = Vec::with_capacity(rel_paths.len());
        for rel in rel_paths {
            let safe_rel = validate_rel_path(rel)?;
            let src = worktree_root.join(&safe_rel);
            if src.is_file() {
                let bytes = std::fs::read(&src)
                    .map_err(|e| format!("read backup source {} failed: {e}", src.display()))?;
                let dst = files_dir.join(&safe_rel);
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("create backup parent failed: {e}"))?;
                }
                std::fs::write(&dst, &bytes)
                    .map_err(|e| format!("write backup file failed: {e}"))?;
                entries.push(DiscardBackupEntry {
                    rel_path: rel.clone(),
                    existed: true,
                    byte_len: bytes.len() as u64,
                });
            } else {
                entries.push(DiscardBackupEntry {
                    rel_path: rel.clone(),
                    existed: false,
                    byte_len: 0,
                });
            }
        }

        let manifest = DiscardBackupManifest {
            id,
            created_ms: now_ms,
            entries,
        };
        write_manifest(&snap_dir.join(BACKUP_MANIFEST_FILE), &manifest)?;
        self.prune_fifo()?;
        Ok(manifest)
    }

    /// Restores exact file contents from `backup_id` back into `worktree_root`.
    pub fn restore_backup(&self, worktree_root: &Path, backup_id: &str) -> Result<usize, String> {
        let snap_dir = self.root.join(backup_id);
        let manifest_raw = std::fs::read_to_string(snap_dir.join(BACKUP_MANIFEST_FILE))
            .map_err(|e| format!("read backup manifest failed: {e}"))?;
        let manifest = parse_manifest(&manifest_raw)?;
        let files_dir = snap_dir.join("files");
        let mut restored = 0usize;
        for entry in manifest.entries {
            let safe_rel = validate_rel_path(&entry.rel_path)?;
            let dst = worktree_root.join(&safe_rel);
            if entry.existed {
                let src = files_dir.join(&safe_rel);
                let bytes = std::fs::read(&src)
                    .map_err(|e| format!("read backed-up file {} failed: {e}", src.display()))?;
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("create restore parent failed: {e}"))?;
                }
                std::fs::write(&dst, &bytes)
                    .map_err(|e| format!("restore file {} failed: {e}", dst.display()))?;
            } else if dst.exists() {
                std::fs::remove_file(&dst)
                    .map_err(|e| format!("remove restored-absent file failed: {e}"))?;
            }
            restored += 1;
        }
        Ok(restored)
    }

    /// Lists retained backup IDs sorted oldest-to-newest (lexicographic timestamp+seq order).
    pub fn list_backup_ids(&self) -> Result<Vec<String>, String> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut ids = Vec::new();
        for entry in std::fs::read_dir(&self.root)
            .map_err(|e| format!("read backup root failed: {e}"))?
        {
            let Ok(entry) = entry else {
                continue;
            };
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                ids.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Deletes the oldest backup snapshot directories whenever count exceeds `MAX_DISCARD_BACKUPS`.
    fn prune_fifo(&self) -> Result<(), String> {
        let ids = self.list_backup_ids()?;
        if ids.len() <= MAX_DISCARD_BACKUPS {
            return Ok(());
        }
        let excess = ids.len() - MAX_DISCARD_BACKUPS;
        for old_id in ids.into_iter().take(excess) {
            let _ = std::fs::remove_dir_all(self.root.join(old_id));
        }
        Ok(())
    }
}

fn validate_rel_path(rel: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(rel);
    if path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!("unsafe backup relative path rejected: {rel}"));
    }
    Ok(path)
}

fn write_manifest(path: &Path, manifest: &DiscardBackupManifest) -> Result<(), String> {
    let mut payload = format!(
        "{{\"id\":\"{}\",\"created_ms\":{},\"entries\":[",
        manifest.id.replace('\\', "\\\\").replace('"', "\\\""),
        manifest.created_ms
    );
    for (idx, e) in manifest.entries.iter().enumerate() {
        if idx > 0 {
            payload.push(',');
        }
        let escaped = e
            .rel_path
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        payload.push_str(&format!(
            "{{\"rel_path\":\"{escaped}\",\"existed\":{},\"byte_len\":{}}}",
            e.existed, e.byte_len
        ));
    }
    payload.push_str("]}");
    let mut file =
        std::fs::File::create(path).map_err(|e| format!("create manifest failed: {e}"))?;
    file.write_all(payload.as_bytes())
        .map_err(|e| format!("write manifest failed: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("sync manifest failed: {e}"))?;
    Ok(())
}

fn parse_manifest(raw: &str) -> Result<DiscardBackupManifest, String> {
    let id = extract_field_str(raw, "id").unwrap_or_default();
    let created_ms = extract_field_u64(raw, "created_ms").unwrap_or(0);
    let mut entries = Vec::new();
    if let Some(arr_start) = raw.find("\"entries\":[") {
        let mut rest = &raw[arr_start + 11..];
        while let Some(obj_start) = rest.find('{') {
            if rest[..obj_start].contains(']') {
                break;
            }
            let body = &rest[obj_start..];
            let Some(obj_end) = body.find('}') else {
                break;
            };
            let chunk = &body[..=obj_end];
            if let Some(rel_path) = extract_field_str(chunk, "rel_path") {
                entries.push(DiscardBackupEntry {
                    rel_path,
                    existed: extract_field_bool(chunk, "existed").unwrap_or(true),
                    byte_len: extract_field_u64(chunk, "byte_len").unwrap_or(0),
                });
            }
            rest = &body[obj_end + 1..];
        }
    }
    Ok(DiscardBackupManifest {
        id,
        created_ms,
        entries,
    })
}

fn extract_field_str(s: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let start = s.find(&pat)? + pat.len();
    let mut chars = s[start..].chars();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                other => out.push(other),
            }
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_field_u64(s: &str, key: &str) -> Option<u64> {
    let pat = format!("\"{key}\":");
    let start = s.find(&pat)? + pat.len();
    let digits: String = s[start..]
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn extract_field_bool(s: &str, key: &str) -> Option<bool> {
    let pat = format!("\"{key}\":");
    let start = s.find(&pat)? + pat.len();
    let tail = s[start..].trim_start();
    if tail.starts_with("true") {
        Some(true)
    } else if tail.starts_with("false") {
        Some(false)
    } else {
        None
    }
}
