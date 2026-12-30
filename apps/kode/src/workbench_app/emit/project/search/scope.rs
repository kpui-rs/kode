// @author kongweiguang
#![deny(unsafe_code)]

//! Single source of truth for syncing `FindModalScope` to `SearchScopeKind` and guarding
//! empty active-file scopes across search, preview, replace, and UI emission.

use kode_core::search::SearchScopeKind;

use crate::search_panel::modal_state::FindModalScope;
use crate::search_panel::view_state::SearchPanelViewState;

/// Sentinel include glob paired with `exclude = ["**"]` when a file-based scope has no active file.
pub(crate) const NO_ACTIVE_FILE_SCOPE_GLOB: &str = "\u{1f}kode-no-active-file-scope";

/// Synchronizes `modal.scope` (`FindModalScope`) into `scope.kind` (`SearchScopeKind`) so search,
/// preview, and replace paths agree on whether `OpenOnly` untitled buffers are included.
pub(crate) fn sync_modal_scope_to_kind(
    view_state: &mut SearchPanelViewState,
    active_relative_path: Option<&str>,
) -> SearchScopeKind {
    let normalized = active_relative_path
        .map(|p| p.replace('\\', "/"))
        .filter(|p| !p.is_empty());
    let kind = match view_state.modal.scope {
        FindModalScope::Project => {
            view_state.modal.directory_scope.clear();
            view_state.modal.current_file_scope = None;
            SearchScopeKind::Project
        }
        FindModalScope::OpenFiles => {
            view_state.modal.directory_scope.clear();
            view_state.modal.current_file_scope = None;
            SearchScopeKind::OpenOnly
        }
        FindModalScope::Directory => {
            let dir = normalized
                .as_deref()
                .and_then(|rel| rel.rsplit_once('/').map(|(d, _)| d))
                .unwrap_or("")
                .to_owned();
            view_state.modal.directory_scope = dir.clone();
            view_state.modal.current_file_scope = normalized;
            SearchScopeKind::Directory(dir)
        }
        FindModalScope::CurrentFile => {
            view_state.modal.directory_scope.clear();
            let current = normalized.clone();
            view_state.modal.current_file_scope = current;
            SearchScopeKind::Directory(normalized.unwrap_or_default())
        }
    };
    view_state.scope.kind = kind.clone();
    kind
}

/// Returns a localized hint when `Directory` or `CurrentFile` is active without an active file.
#[must_use]
pub(crate) fn empty_active_scope_hint(
    scope: FindModalScope,
    active_relative_path: Option<&str>,
) -> Option<String> {
    let has_active = active_relative_path.is_some_and(|p| !p.is_empty());
    if matches!(
        scope,
        FindModalScope::Directory | FindModalScope::CurrentFile
    ) && !has_active
    {
        Some(crate::workbench_app::i18n::tr("search-scope-no-active-file"))
    } else {
        None
    }
}
