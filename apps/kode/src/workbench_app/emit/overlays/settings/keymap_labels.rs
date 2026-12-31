// @author kongweiguang
#![deny(unsafe_code)]

//! Localized titles for preset keymap action IDs so `zh-CN` shows zero raw English labels.

use crate::workbench_app::i18n::tr;

/// Maps every built-in preset action ID to its shared Fluent message key.
#[must_use]
pub(crate) fn action_label_key(action_id: &str) -> Option<&'static str> {
    ACTION_LABEL_KEYS
        .iter()
        .find_map(|&(id, key)| (id == action_id).then_some(key))
}

const ACTION_LABEL_KEYS: &[(&str, &str)] = &[
    ("workbench.recentFiles", "km-act-recent-files"),
    ("workbench.recentLocations", "km-act-recent-locations"),
    ("workbench.gotoWorkspaceSymbol", "km-act-goto-workspace-symbol"),
    ("workbench.navBack", "km-act-nav-back"),
    ("workbench.navForward", "km-act-nav-forward"),
    ("workbench.focusBreadcrumbs", "km-act-focus-breadcrumbs"),
    ("workbench.jumpToSource", "km-act-jump-to-source"),
    ("editor.gotoLine", "cmd-quickopen-goto-line"),
    ("editor.gotoSymbol", "cmd-quickopen-symbols"),
    ("editor.toggleBookmark", "km-act-toggle-bookmark"),
    ("editor.showBookmarks", "km-act-show-bookmarks"),
    ("view.toggleCommit", "km-act-toggle-commit"),
    ("view.toggleTerminal", "cmd-view-toggle-terminal"),
    ("view.toggleProblems", "cmd-view-toggle-problems"),
    ("view.toggleOutline", "cmd-view-toggle-outline"),
    ("view.hideActiveToolWindow", "km-act-hide-active-tool"),
    ("view.hideAllToolWindows", "km-act-hide-all-tools"),
    ("view.prevTab", "km-act-prev-tab"),
    ("view.nextTab", "km-act-next-tab"),
    ("search.findInFiles", "cmd-edit-find-in-files"),
    ("search.replaceInFiles", "km-act-replace-in-files"),
    ("editor.undo", "cmd-edit-undo"),
    ("editor.redo", "cmd-edit-redo"),
    ("editor.deleteLine", "km-act-delete-line"),
    ("editor.duplicateLine", "km-act-duplicate-line"),
    ("editor.joinLines", "cmd-edit-join-lines"),
    ("editor.toggleCase", "cmd-edit-toggle-case"),
    ("editor.extendSelection", "km-act-extend-selection"),
    ("editor.shrinkSelection", "km-act-shrink-selection"),
    ("editor.selectNextOccurrence", "km-act-select-next-occ"),
    ("editor.unselectOccurrence", "km-act-unselect-occ"),
    ("editor.selectAllOccurrences", "km-act-select-all-occ"),
    ("editor.moveLineUp", "km-act-move-line-up"),
    ("editor.moveLineDown", "km-act-move-line-down"),
    ("editor.lineComment", "cmd-edit-line-comment"),
    ("editor.blockComment", "cmd-edit-block-comment"),
    ("editor.formatDocument", "km-act-format-document"),
    ("editor.collapseFold", "km-act-collapse-fold"),
    ("editor.expandFold", "km-act-expand-fold"),
    ("editor.foldAll", "cmd-edit-fold-all"),
    ("editor.unfoldAll", "cmd-edit-unfold-all"),
    ("editor.gotoMatchingBracket", "km-act-goto-matching-bracket"),
    ("editor.toggleWordWrap", "cmd-view-word-wrap"),
    ("find.open", "cmd-editor-find"),
    ("find.replace", "cmd-editor-replace"),
    ("find.next", "km-act-find-next"),
    ("find.prev", "km-act-find-prev"),
    ("file.new", "cmd-file-new"),
    ("file.save", "cmd-file-save-active"),
    ("file.saveAll", "cmd-file-save-all"),
    ("file.rename", "km-act-file-rename"),
    ("terminal.new", "cmd-terminal-new"),
    ("terminal.close", "cmd-terminal-close"),
    ("lsp.gotoDefinition", "cmd-lsp-goto-definition"),
    ("lsp.findReferences", "km-act-find-references"),
    ("lsp.gotoImplementation", "km-act-goto-implementation"),
    ("lsp.triggerCompletion", "km-act-trigger-completion"),
    ("lsp.hover", "km-act-lsp-hover"),
    ("lsp.signatureHelp", "km-act-signature-help"),
    ("lsp.codeAction", "km-act-code-action"),
    ("lsp.rename", "km-act-lsp-rename"),
    ("lsp.nextDiagnostic", "km-act-next-diagnostic"),
    ("lsp.prevDiagnostic", "km-act-prev-diagnostic"),
    ("git.openCommit", "cmd-git-commit"),
    ("git.commitAndPush", "km-act-git-commit-push"),
    ("git.push", "cmd-git-push"),
    ("git.pull", "cmd-git-update"),
    ("git.showDiff", "km-act-git-show-diff"),
    ("git.rollback", "km-act-git-rollback"),
    ("git.nextHunk", "km-act-git-next-hunk"),
    ("git.prevHunk", "km-act-git-prev-hunk"),
    ("git.prevChangedFile", "km-act-git-prev-file"),
    ("git.nextChangedFile", "km-act-git-next-file"),
    ("git.openBranchesPopup", "cmd-git-branches"),
    ("git.toggleBlame", "km-act-git-toggle-blame"),
    ("settings.openKeymaps", "km-act-open-keymaps"),
    ("workbench.searchEverywhere", "common-settings-sc-everywhere"),
    ("workbench.commandPalette", "common-settings-sc-actions"),
    ("workbench.quickOpen", "common-settings-sc-files"),
    ("settings.open", "common-settings-sc-settings"),
    ("view.closeTab", "common-settings-sc-close-tab"),
    ("view.reopenClosedTab", "cmd-file-reopen-closed-tab"),
    ("view.toggleProject", "common-settings-sc-docks"),
    ("view.toggleGitLog", "cmd-git-log"),
];

/// Resolves the active-locale display label for a keymap action ID, falling back to a readable
/// title only for unknown user-defined command IDs.
#[must_use]
pub(crate) fn localized_action_label(action_id: &str) -> String {
    if let Some(key) = action_label_key(action_id) {
        tr(key)
    } else {
        humanize_action_id(action_id)
    }
}

/// Resolves the display label for a keymap action ID in an explicit locale without mutating
/// global test state.
#[cfg(test)]
#[must_use]
pub(crate) fn localized_action_label_in(
    locale: kode_core::i18n::LocaleId,
    action_id: &str,
) -> String {
    if let Some(key) = action_label_key(action_id) {
        crate::workbench_app::i18n::tr_in(locale, key)
    } else {
        humanize_action_id(action_id)
    }
}

/// Converts dotted command IDs (`editor.gotoLine`) into readable titles (`Editor: Goto Line`).
fn humanize_action_id(id: &str) -> String {
    let mut parts = id.splitn(2, '.');
    let scope = parts.next().unwrap_or(id);
    let name = parts.next().unwrap_or("");
    let title_word = |w: &str| {
        let mut out = String::new();
        for (i, ch) in w.chars().enumerate() {
            if i == 0 {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
            } else if ch.is_uppercase() {
                out.push(' ');
                out.push(ch);
            } else if ch == '_' {
                out.push(' ');
            } else {
                out.push(ch);
            }
        }
        out
    };
    if name.is_empty() {
        title_word(scope)
    } else {
        format!("{}: {}", title_word(scope), title_word(name))
    }
}
