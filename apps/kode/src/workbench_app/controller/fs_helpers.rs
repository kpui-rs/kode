// @author kongweiguang
#![deny(unsafe_code)]

//! Filesystem directory helper relocated out of `emit/` (`BUG-H-A13`).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::workbench_app::emit::statusbar::breadcrumbs::BreadcrumbDropdownEntry;

/// Reads directory siblings synchronously for background workers or headless tests.
///
/// Honors `cancel` between entries and sorts directories before files case-insensitively.
#[allow(
    dead_code,
    reason = "Used by Wave C breadcrumb IO worker and deterministic unit tests."
)]
pub(crate) fn list_dir_entries_sync(
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<BreadcrumbDropdownEntry>, String> {
    let reader = std::fs::read_dir(dir).map_err(|error| {
        let path_str = dir.display().to_string();
        let err_str = error.to_string();
        crate::workbench_app::i18n::tr_args(
            "explorer-dir-read-failed",
            &[
                ("path", kode_core::i18n::ArgValue::Str(&path_str)),
                ("err", kode_core::i18n::ArgValue::Str(&err_str)),
            ],
        )
    })?;
    let mut entries = Vec::new();
    for item in reader {
        if cancel.load(Ordering::Acquire) {
            return Err("cancelled".to_owned());
        }
        let Ok(entry) = item else {
            continue;
        };
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
        let label = entry.file_name().to_string_lossy().into_owned();
        entries.push(BreadcrumbDropdownEntry {
            label,
            path,
            is_dir,
            line: None,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
    });
    Ok(entries)
}
